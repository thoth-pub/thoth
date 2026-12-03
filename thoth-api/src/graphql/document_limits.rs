//! Size limits on GraphQL documents, checked before the document is parsed.
//!
//! The pinned Juniper release parses, validates and executes a document
//! recursively and without limits (RUSTSEC-2026-0416, RUSTSEC-2026-0417): a
//! deeply nested document overflows the stack, which aborts the process, and a
//! small document with fragments that spread each other can expand into an
//! enormous number of fields. Juniper 0.17.2 enforces limits itself; until
//! Thoth is on that release, this module applies the same limits at the
//! request boundary.
//!
//! The check reads the document with Juniper's own lexer, so it sees exactly
//! the tokens Juniper's parser would see, and it never recurses. A document
//! the lexer refuses is left to Juniper, which refuses it in the same lexer
//! pass before any recursive parsing and returns its ordinary error.

use std::collections::HashMap;

use juniper::{
    http::GraphQLResponse,
    parser::{Lexer, SourcePosition, Token},
    validation::RuleError,
    GraphQLError, ScalarValue,
};

/// Deepest allowed nesting of `{`, `(` and `[` in a document.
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
        }
    }
}

/// One operation or fragment definition, as far as the limits need it.
#[derive(Default)]
struct Definition<'a> {
    /// Names in the definition's own text.
    names: usize,
    /// Fragments the definition spreads, once per spread.
    spreads: Vec<&'a str>,
}

/// Check a document against the limits.
///
/// Returns the first limit the document exceeds, with the position of the
/// token that exceeded it, or `None` when the document is within every limit
/// or the lexer refuses it.
pub fn check_document(source: &str) -> Option<(DocumentLimit, SourcePosition)> {
    let mut depth = 0usize;
    let mut tokens = 0usize;

    // Fragment definitions by name, and every other definition.
    let mut fragments: HashMap<&str, Definition<'_>> = HashMap::new();
    let mut operations: Vec<Definition<'_>> = Vec::new();
    let mut current: Definition<'_> = Definition::default();
    // `Some(name)` while the current definition is a fragment.
    let mut current_fragment: Option<&str> = None;
    // Set by the `fragment` keyword that opens a definition, until its name.
    let mut expect_fragment_name = false;
    // Set by `...`, until the next token says what it spreads.
    let mut after_ellipsis = false;
    let mut first_position = None;

    for result in Lexer::new(source) {
        let Ok(spanning) = result else {
            // Juniper's parser collects every token before it parses, so it
            // refuses this document without recursing.
            return None;
        };
        let position = spanning.span.start;
        first_position.get_or_insert(position);

        if spanning.item == Token::EndOfFile {
            break;
        }

        tokens += 1;
        if tokens > MAX_DOCUMENT_TOKENS {
            return Some((DocumentLimit::Tokens, position));
        }

        let was_after_ellipsis = std::mem::take(&mut after_ellipsis);

        match spanning.item {
            Token::CurlyOpen | Token::ParenOpen | Token::BracketOpen => {
                depth += 1;
                if depth > MAX_DOCUMENT_DEPTH {
                    return Some((DocumentLimit::Depth, position));
                }
            }
            Token::CurlyClose | Token::ParenClose | Token::BracketClose => {
                depth = depth.saturating_sub(1);
                if depth == 0 && spanning.item == Token::CurlyClose {
                    // The selection set that ends a definition.
                    let finished = std::mem::take(&mut current);
                    match current_fragment.take() {
                        // A repeated fragment name is a validation error;
                        // count the larger body.
                        Some(name) => {
                            let entry = fragments.entry(name).or_default();
                            if finished.names + finished.spreads.len()
                                >= entry.names + entry.spreads.len()
                            {
                                *entry = finished;
                            }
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
                    current.spreads.push(name);
                }
            }
            _ => {}
        }
    }

    // A definition the document never closed is refused by the parser; count
    // it all the same.
    operations.push(current);

    let position = first_position.unwrap_or_else(SourcePosition::new_origin);
    let mut expanded: HashMap<&str, usize> = HashMap::new();
    for name in fragments.keys() {
        if expanded_names(name, &fragments, &mut expanded) > MAX_EXPANDED_NAMES {
            return Some((DocumentLimit::ExpandedNames, position));
        }
    }
    for operation in &operations {
        let mut total = operation.names;
        for spread in &operation.spreads {
            total = total.saturating_add(expanded.get(spread).copied().unwrap_or(0));
        }
        if total > MAX_EXPANDED_NAMES {
            return Some((DocumentLimit::ExpandedNames, position));
        }
    }

    None
}

/// The number of names in a fragment once its spreads are expanded, capped
/// just above the limit.
///
/// Iterative, with one result per fragment, so its cost is linear in the size
/// of the document whatever the shape of the spreads. A spread that closes a
/// cycle counts as nothing: validation refuses the cycle, and every fragment
/// on it is still counted once.
fn expanded_names<'a>(
    root: &'a str,
    fragments: &HashMap<&'a str, Definition<'a>>,
    expanded: &mut HashMap<&'a str, usize>,
) -> usize {
    const IN_PROGRESS: usize = usize::MAX;
    let cap = MAX_EXPANDED_NAMES + 1;

    // Each entry is a fragment and the index of its next spread to visit.
    let mut stack: Vec<(&'a str, usize, usize)> = Vec::new();
    if let Some(&done) = expanded.get(root) {
        return done;
    }
    let Some(definition) = fragments.get(root) else {
        return 0;
    };
    expanded.insert(root, IN_PROGRESS);
    stack.push((root, 0, definition.names));

    let mut result = 0;
    while let Some((name, next, total)) = stack.pop() {
        let definition = &fragments[name];
        match definition.spreads.get(next) {
            Some(&spread) => match expanded.get(spread).copied() {
                Some(IN_PROGRESS) => stack.push((name, next + 1, total)),
                Some(done) => stack.push((name, next + 1, total.saturating_add(done).min(cap))),
                None => match fragments.get(spread) {
                    Some(inner) => {
                        stack.push((name, next, total));
                        expanded.insert(spread, IN_PROGRESS);
                        stack.push((spread, 0, inner.names));
                    }
                    // An unknown fragment is a validation error.
                    None => stack.push((name, next + 1, total)),
                },
            },
            None => {
                let total = total.min(cap);
                expanded.insert(name, total);
                result = total;
            }
        }
    }
    result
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

    #[test]
    fn a_long_chain_of_fragments_passes() {
        let mut source = String::from("{...f0}");
        for i in 0..1_000 {
            source += &format!("fragment f{i} on Q{{...f{}}}", i + 1);
        }
        source += "fragment f1000 on Q{b}";
        assert_eq!(limit_of(&source), None);
    }

    #[test]
    fn fragment_cycles_are_left_to_validation() {
        assert_eq!(
            limit_of("{...a} fragment a on Q{...b ...b} fragment b on Q{...a ...a}"),
            None
        );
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
