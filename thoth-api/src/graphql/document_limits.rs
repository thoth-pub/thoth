//! Size limits on GraphQL documents, checked before the document is parsed.
//!
//! The pinned Juniper release parses, validates and executes a document
//! recursively and without limits (RUSTSEC-2026-0416, RUSTSEC-2026-0417): a
//! deeply nested document overflows the stack, which aborts the process, and a
//! small document with fragments that spread each other can expand into an
//! enormous amount of work. Juniper 0.17.2 enforces limits itself; until
//! Thoth is on that release, this module applies comparable limits at the
//! request boundary. They narrow what a single request can cost; the upgrade
//! remains the remedy.
//!
//! The check reads the document with Juniper's own lexer, so it sees exactly
//! the tokens Juniper's parser would see, and it never recurses. A document
//! the lexer refuses is left to Juniper, which refuses it in the same lexer
//! pass before any recursive parsing and returns its ordinary error.
//!
//! A fragment defined twice and fragments that spread each other in a cycle
//! are refused here, although Juniper's validation refuses both as well:
//! finding them is itself the unbounded work in the pinned release.

use std::collections::HashMap;

use juniper::{
    http::GraphQLResponse,
    parser::{Lexer, SourcePosition, Token},
    validation::RuleError,
    GraphQLError, ScalarValue,
};

/// Deepest allowed nesting of `{`, `(` and `[`, counted through fragment
/// spreads: a spread adds the spread fragment's own depth to the depth of the
/// place that spreads it.
pub const MAX_DOCUMENT_DEPTH: usize = 64;

/// Most tokens allowed in a document. A string value is one token whatever
/// its length.
pub const MAX_DOCUMENT_TOKENS: usize = 15_000;

/// Most names allowed in any one operation or fragment once its fragment
/// spreads are expanded.
pub const MAX_EXPANDED_NAMES: usize = 15_000;

/// The limit a document exceeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentLimit {
    Depth,
    Tokens,
    ExpandedNames,
    DuplicateFragment,
    FragmentCycle,
}

impl DocumentLimit {
    fn message(self) -> String {
        match self {
            DocumentLimit::Depth => format!(
                "The GraphQL document is nested more than {MAX_DOCUMENT_DEPTH} levels deep."
            ),
            DocumentLimit::Tokens => {
                format!("The GraphQL document has more than {MAX_DOCUMENT_TOKENS} tokens.")
            }
            DocumentLimit::ExpandedNames => format!(
                "The GraphQL document selects more than {MAX_EXPANDED_NAMES} names once its \
                 fragments are expanded."
            ),
            DocumentLimit::DuplicateFragment => {
                "The GraphQL document defines a fragment more than once.".to_string()
            }
            DocumentLimit::FragmentCycle => {
                "The GraphQL document has fragments that spread each other in a cycle.".to_string()
            }
        }
    }
}

type Refusal = (DocumentLimit, SourcePosition);

/// One operation or fragment definition, as far as the limits need it.
#[derive(Default)]
struct Definition<'a> {
    /// Where the definition starts.
    position: Option<SourcePosition>,
    /// Names in the definition's own text.
    names: usize,
    /// Deepest bracket nesting in the definition's own text.
    depth: usize,
    /// Each fragment spread: the fragment's name and the bracket depth of the
    /// spread.
    spreads: Vec<(&'a str, usize)>,
}

impl Definition<'_> {
    fn position(&self) -> SourcePosition {
        self.position.unwrap_or_else(SourcePosition::new_origin)
    }
}

/// Check a document against the limits.
///
/// Returns the first limit the document exceeds, with the position of the
/// token or definition that exceeded it, or `None` when the document is
/// within every limit or the lexer refuses it.
pub fn check_document(source: &str) -> Option<Refusal> {
    let mut depth = 0usize;
    let mut tokens = 0usize;

    // Fragment definitions in document order, their index by name, and every
    // other definition.
    let mut fragments: Vec<Definition<'_>> = Vec::new();
    let mut fragment_index: HashMap<&str, usize> = HashMap::new();
    let mut operations: Vec<Definition<'_>> = Vec::new();
    let mut current: Definition<'_> = Definition::default();
    // `Some(name)` while the current definition is a fragment.
    let mut current_fragment: Option<&str> = None;
    // Set by the `fragment` keyword that opens a definition, until its name.
    let mut expect_fragment_name = false;
    // Set by `...`, until the next token says what it spreads.
    let mut after_ellipsis = false;

    for result in Lexer::new(source) {
        let Ok(spanning) = result else {
            // Juniper's parser collects every token before it parses, so it
            // refuses this document without recursing.
            return None;
        };
        let position = spanning.span.start;

        if spanning.item == Token::EndOfFile {
            break;
        }

        tokens += 1;
        if tokens > MAX_DOCUMENT_TOKENS {
            return Some((DocumentLimit::Tokens, position));
        }
        current.position.get_or_insert(position);

        let was_after_ellipsis = std::mem::take(&mut after_ellipsis);

        match spanning.item {
            Token::CurlyOpen | Token::ParenOpen | Token::BracketOpen => {
                depth += 1;
                if depth > MAX_DOCUMENT_DEPTH {
                    return Some((DocumentLimit::Depth, position));
                }
                current.depth = current.depth.max(depth);
            }
            Token::CurlyClose | Token::ParenClose | Token::BracketClose => {
                depth = depth.saturating_sub(1);
                if depth == 0 && spanning.item == Token::CurlyClose {
                    // The selection set that ends a definition.
                    let finished = std::mem::take(&mut current);
                    match current_fragment.take() {
                        Some(name) => {
                            if fragment_index.insert(name, fragments.len()).is_some() {
                                return Some((
                                    DocumentLimit::DuplicateFragment,
                                    finished.position(),
                                ));
                            }
                            fragments.push(finished);
                        }
                        None => operations.push(finished),
                    }
                }
            }
            Token::Ellipsis => after_ellipsis = true,
            Token::Name(name) => {
                current.names += 1;
                if expect_fragment_name {
                    expect_fragment_name = false;
                    current_fragment = Some(name);
                } else if depth == 0 && name == "fragment" && current.names == 1 {
                    expect_fragment_name = true;
                } else if was_after_ellipsis && name != "on" {
                    current.spreads.push((name, depth));
                }
            }
            _ => {}
        }
    }

    // A definition the document never closed is refused by the parser; count
    // it all the same.
    operations.push(current);

    let expanded = match expand_fragments(&fragments, &fragment_index) {
        Ok(expanded) => expanded,
        Err(refusal) => return Some(refusal),
    };
    for operation in &operations {
        let mut total = Expanded {
            names: operation.names,
            depth: operation.depth,
        };
        for &(spread, site) in &operation.spreads {
            // An unknown fragment is a validation error.
            if let Some(&index) = fragment_index.get(spread) {
                total.add(expanded[index], site);
            }
        }
        if let Some(limit) = total.limit() {
            return Some((limit, operation.position()));
        }
    }

    None
}

/// The size of a definition once its fragment spreads are expanded.
#[derive(Clone, Copy)]
struct Expanded {
    names: usize,
    depth: usize,
}

impl Expanded {
    /// Add a fragment spread at bracket depth `site`.
    fn add(&mut self, fragment: Expanded, site: usize) {
        self.names = self.names.saturating_add(fragment.names);
        self.depth = self.depth.max(site.saturating_add(fragment.depth));
    }

    fn limit(self) -> Option<DocumentLimit> {
        if self.depth > MAX_DOCUMENT_DEPTH {
            Some(DocumentLimit::Depth)
        } else if self.names > MAX_EXPANDED_NAMES {
            Some(DocumentLimit::ExpandedNames)
        } else {
            None
        }
    }
}

/// The expanded size of every fragment, in the order of `fragments`.
///
/// Fails on the first fragment that is over a limit or that reaches itself
/// through its spreads. Iterative, with one result per fragment, so its cost
/// is linear in the size of the document whatever the shape of the spreads.
fn expand_fragments(
    fragments: &[Definition<'_>],
    fragment_index: &HashMap<&str, usize>,
) -> Result<Vec<Expanded>, Refusal> {
    #[derive(Clone, Copy)]
    enum State {
        New,
        InProgress,
        Done(Expanded),
    }

    let mut states = vec![State::New; fragments.len()];
    // Each entry is a fragment, the index of its next spread to visit and its
    // size so far.
    let mut stack: Vec<(usize, usize, Expanded)> = Vec::new();

    for root in 0..fragments.len() {
        if !matches!(states[root], State::New) {
            continue;
        }
        states[root] = State::InProgress;
        stack.push((root, 0, own_size(&fragments[root])));

        while let Some((index, next, mut total)) = stack.pop() {
            let fragment = &fragments[index];
            let Some(&(spread, site)) = fragment.spreads.get(next) else {
                if let Some(limit) = total.limit() {
                    return Err((limit, fragment.position()));
                }
                states[index] = State::Done(total);
                continue;
            };
            // An unknown fragment is a validation error.
            let Some(&target) = fragment_index.get(spread) else {
                stack.push((index, next + 1, total));
                continue;
            };
            match states[target] {
                State::InProgress => {
                    return Err((DocumentLimit::FragmentCycle, fragment.position()));
                }
                State::Done(done) => {
                    total.add(done, site);
                    stack.push((index, next + 1, total));
                }
                State::New => {
                    // Come back to this spread once its fragment is done.
                    stack.push((index, next, total));
                    states[target] = State::InProgress;
                    stack.push((target, 0, own_size(&fragments[target])));
                }
            }
        }
    }

    Ok(states
        .into_iter()
        .map(|state| match state {
            State::Done(done) => done,
            // Every fragment is done once the loop above ends.
            State::New | State::InProgress => Expanded { names: 0, depth: 0 },
        })
        .collect())
}

fn own_size(definition: &Definition<'_>) -> Expanded {
    Expanded {
        names: definition.names,
        depth: definition.depth,
    }
}

/// The response for a document over a limit.
///
/// A `GraphQLError::ValidationError`, so `GraphQLResponse::is_ok()` is `false`
/// and the handler's existing branch answers HTTP 400 with the ordinary
/// `{"errors":[{"message","locations"}]}` body.
pub fn rejection_response<S>(limit: DocumentLimit, position: SourcePosition) -> GraphQLResponse<S>
where
    S: ScalarValue,
{
    GraphQLResponse::from_result(Err(GraphQLError::ValidationError(vec![RuleError::new(
        &limit.message(),
        &[position],
    )])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(depth: usize) -> String {
        format!("{}{}", "{a".repeat(depth), "}".repeat(depth))
    }

    fn limit_of(source: &str) -> Option<DocumentLimit> {
        check_document(source).map(|(limit, _)| limit)
    }

    #[test]
    fn ordinary_documents_pass() {
        assert_eq!(limit_of("{ works(limit: 10) { workId fullTitle } }"), None);
        assert_eq!(
            limit_of(
                "query Q($id: Uuid!) { work(workId: $id) { ...W contributions { ...C } } } \
                 fragment W on Work { workId imprint { publisher { publisherName } } } \
                 fragment C on Contribution { fullName ... on Contribution { lastName } }"
            ),
            None
        );
    }

    #[test]
    fn depth_at_the_limit_passes_and_one_more_is_refused() {
        assert_eq!(limit_of(&nested(MAX_DOCUMENT_DEPTH)), None);
        assert_eq!(
            limit_of(&nested(MAX_DOCUMENT_DEPTH + 1)),
            Some(DocumentLimit::Depth)
        );
    }

    #[test]
    fn nested_input_values_count_towards_depth() {
        let lists = format!(
            "{{a(b: {}1{})}}",
            "[".repeat(MAX_DOCUMENT_DEPTH),
            "]".repeat(MAX_DOCUMENT_DEPTH)
        );
        assert_eq!(limit_of(&lists), Some(DocumentLimit::Depth));
    }

    #[test]
    fn a_very_deep_document_is_refused_without_overflowing() {
        assert_eq!(limit_of(&nested(100_000)), Some(DocumentLimit::Depth));
    }

    #[test]
    fn braces_inside_strings_and_comments_do_not_count() {
        let source = format!(
            "{{a(b: \"{}\") # {}\n}}",
            "{".repeat(MAX_DOCUMENT_DEPTH * 2),
            "{".repeat(MAX_DOCUMENT_DEPTH * 2)
        );
        assert_eq!(limit_of(&source), None);
    }

    #[test]
    fn tokens_at_the_limit_pass_and_one_more_is_refused() {
        // Two braces and one name per field; spreads none.
        let at_limit = format!("{{{}}}", "a ".repeat(MAX_DOCUMENT_TOKENS - 2));
        assert_eq!(limit_of(&at_limit), None);
        let over = format!("{{{}}}", "a ".repeat(MAX_DOCUMENT_TOKENS - 1));
        assert_eq!(limit_of(&over), Some(DocumentLimit::Tokens));
    }

    #[test]
    fn a_long_string_is_one_token() {
        let source = format!("{{a(b: \"{}\")}}", "x ".repeat(100_000));
        assert_eq!(limit_of(&source), None);
    }

    #[test]
    fn fragments_that_double_each_other_are_refused() {
        let mut source = String::from("{...f0}");
        for i in 0..30 {
            source += &format!("fragment f{i} on Q{{...f{} ...f{}}}", i + 1, i + 1);
        }
        source += "fragment f30 on Q{b}";
        assert_eq!(limit_of(&source), Some(DocumentLimit::ExpandedNames));
    }

    #[test]
    fn an_unused_doubling_fragment_is_still_refused() {
        let mut source = String::from("{a}");
        for i in 0..30 {
            source += &format!("fragment f{i} on Q{{...f{} ...f{}}}", i + 1, i + 1);
        }
        source += "fragment f30 on Q{b}";
        assert_eq!(limit_of(&source), Some(DocumentLimit::ExpandedNames));
    }

    /// `{...f0}` and `links` fragments that each spread the next one.
    fn chain(links: usize, link: impl Fn(usize) -> String) -> String {
        let mut source = String::from("{...f0}");
        for i in 0..links {
            source += &link(i);
        }
        source += &format!("fragment f{links} on Q{{b}}");
        source
    }

    #[test]
    fn a_chain_of_fragments_counts_one_level_for_each_spread() {
        let plain = |i: usize| format!("fragment f{i} on Q{{...f{}}}", i + 1);
        // The operation's braces, then one level for each fragment.
        assert_eq!(limit_of(&chain(MAX_DOCUMENT_DEPTH - 2, plain)), None);
        assert_eq!(
            limit_of(&chain(MAX_DOCUMENT_DEPTH - 1, plain)),
            Some(DocumentLimit::Depth)
        );
        assert_eq!(limit_of(&chain(1_800, plain)), Some(DocumentLimit::Depth));
    }

    #[test]
    fn nesting_inside_fragments_counts_towards_depth() {
        let nesting = |i: usize| format!("fragment f{i} on Q{{q{{...f{}}}}}", i + 1);
        // Two levels for each link, then the operation's and the last
        // fragment's braces.
        assert_eq!(limit_of(&chain(MAX_DOCUMENT_DEPTH / 2 - 1, nesting)), None);
        assert_eq!(
            limit_of(&chain(MAX_DOCUMENT_DEPTH / 2, nesting)),
            Some(DocumentLimit::Depth)
        );
        assert_eq!(limit_of(&chain(500, nesting)), Some(DocumentLimit::Depth));
    }

    #[test]
    fn a_deep_fragment_no_operation_spreads_is_still_refused() {
        let deep = format!(
            "{{a}} fragment f on Q{{...g}} fragment g on Q{}",
            nested(MAX_DOCUMENT_DEPTH)
        );
        assert_eq!(limit_of(&deep), Some(DocumentLimit::Depth));
    }

    #[test]
    fn fragment_cycles_are_refused() {
        assert_eq!(
            limit_of("{...a} fragment a on Q{...b ...b} fragment b on Q{...a ...a}"),
            Some(DocumentLimit::FragmentCycle)
        );
        assert_eq!(
            limit_of("{a} fragment a on Q{...a}"),
            Some(DocumentLimit::FragmentCycle)
        );
    }

    #[test]
    fn a_cycle_with_fan_out_is_refused() {
        // Every fragment spreads the last one, the one before it and the next
        // one twice; the last one spreads the one before it.
        let levels = 40;
        let mut source = String::from("{...v0}");
        for i in 0..levels {
            source += &format!("fragment v{i} on Q{{...v{levels}");
            if i > 0 {
                source += &format!(" ...v{}", i - 1);
            }
            source += &format!(" ...v{} ...v{}}}", i + 1, i + 1);
        }
        source += &format!("fragment v{levels} on Q{{...v{}}}", levels - 1);
        assert_eq!(limit_of(&source), Some(DocumentLimit::FragmentCycle));
    }

    #[test]
    fn a_fragment_defined_twice_is_refused() {
        assert_eq!(
            limit_of("{...a} fragment a on Q{b} fragment a on Q{b}"),
            Some(DocumentLimit::DuplicateFragment)
        );
        // Each copy spreads the next fragment once, which doubles the work of
        // Juniper's own cycle check at every level.
        let mut source = String::from("{...d0}");
        for i in 0..40 {
            for _ in 0..2 {
                source += &format!("fragment d{i} on Q{{...d{}}}", i + 1);
            }
        }
        source += "fragment d40 on Q{a}";
        assert_eq!(limit_of(&source), Some(DocumentLimit::DuplicateFragment));
    }

    #[test]
    fn spreads_of_unknown_fragments_are_left_to_validation() {
        assert_eq!(limit_of("{...missing ...missing}"), None);
    }

    #[test]
    fn a_field_named_fragment_is_not_a_definition() {
        assert_eq!(limit_of("{ fragment on { fragment } ...x }"), None);
    }

    #[test]
    fn documents_the_lexer_refuses_are_left_to_juniper() {
        assert_eq!(limit_of("{ a(b: \"unterminated) }"), None);
        assert_eq!(limit_of("{ a ? }"), None);
        assert_eq!(limit_of(""), None);
    }

    #[test]
    fn the_rejection_is_an_ordinary_error_response() {
        let (limit, position) = check_document(&nested(MAX_DOCUMENT_DEPTH + 1)).unwrap();
        let response = rejection_response::<juniper::DefaultScalarValue>(limit, position);
        assert!(!response.is_ok());
        let body = serde_json::to_value(&response).unwrap();
        assert!(body.get("data").is_none());
        assert_eq!(
            body["errors"][0]["message"],
            "The GraphQL document is nested more than 64 levels deep."
        );
        assert_eq!(body["errors"][0]["locations"][0]["line"], 1);
    }
}
