mod arguments;
mod commands;

lazy_static::lazy_static! {
    static ref THOTH: clap::Command = clap::Command::new(env!("CARGO_PKG_NAME"))
        .version(clap::crate_version!())
        .author(clap::crate_authors!("\n"))
        .about(env!("CARGO_PKG_DESCRIPTION"))
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(commands::MIGRATE.clone())
        .subcommand(commands::start::COMMAND.clone())
        .subcommand(commands::INIT.clone())
        .subcommand(commands::cache::COMMAND.clone())
        .subcommand(commands::zitadel::COMMAND.clone())
        .subcommand(commands::publisher_services::COMMAND.clone())
        .subcommand(commands::worker::COMMAND.clone());
}

fn main() -> thoth::errors::ThothResult<()> {
    // load environment variables from `.env`
    dotenv::dotenv().ok();

    match THOTH.clone().get_matches().subcommand() {
        Some(("start", start_arguments)) => match start_arguments.subcommand() {
            Some(("graphql-api", arguments)) => commands::start::graphql_api(arguments),
            Some(("export-api", arguments)) => commands::start::export_api(arguments),
            Some(("oai-api", arguments)) => commands::start::oai_api(arguments),
            // The worker's run function answers its exit code; this entry
            // point is the only caller of `std::process::exit`.
            Some(("worker", arguments)) => std::process::exit(commands::start::worker(arguments)),
            _ => unreachable!(),
        },
        Some(("migrate", arguments)) => commands::migrate(arguments),
        Some(("init", arguments)) => commands::run_init(
            || commands::run_migrations(arguments),
            || commands::start::graphql_api(arguments),
        ),
        Some(("cache", arguments)) => match arguments.subcommand() {
            Some(("delete", _)) => commands::cache::delete(arguments),
            _ => unreachable!(),
        },
        Some(("zitadel", arguments)) => match arguments.subcommand() {
            Some(("setup", _)) => commands::zitadel::setup(arguments),
            _ => unreachable!(),
        },
        Some(("worker", arguments)) => match arguments.subcommand() {
            Some(("health", arguments)) => std::process::exit(commands::worker::health(arguments)),
            _ => unreachable!(),
        },
        Some(("publisher-services", arguments)) => match arguments.subcommand() {
            Some(("migration-backfill", arguments)) => match arguments.subcommand() {
                Some(("dry-run", arguments)) => commands::publisher_services::dry_run(arguments),
                Some(("apply", arguments)) => commands::publisher_services::apply(arguments),
                _ => unreachable!(),
            },
            _ => unreachable!(),
        },
        _ => unreachable!(),
    }
}

#[test]
fn test_cli() {
    THOTH.clone().debug_assert();
}

/// One process-wide lock for every test that mutates the environment.
///
/// Two control-argument test modules drive environment variables that the
/// **whole** `THOTH` command tree observes when it is parsed, so a per-module
/// lock is not enough: one module's temporary invalid value would otherwise make
/// the other module's parse of the same tree fail. Sharing one lock is what
/// keeps both deterministic.
#[cfg(test)]
mod test_env_lock {
    use std::sync::{Mutex, MutexGuard};

    pub(super) static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Hold the shared lock without changing anything.
    ///
    /// A test that only *parses* the command tree still has to hold it: another
    /// test's temporary invalid value for any environment-bound argument would
    /// otherwise make this parse fail on an argument it never mentioned.
    pub(super) fn hold() -> MutexGuard<'static, ()> {
        let guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        initialise_command_tree();
        guard
    }

    /// Force the shared `lazy_static` command tree to build while the
    /// environment is still ambient.
    ///
    /// `clap`'s `Arg::env` captures a variable's value when the `Arg` is
    /// **constructed**, and `THOTH` is constructed once per process. A command
    /// tree first built while some test held a deliberately invalid value would
    /// keep that value for the life of the process, and every later parse would
    /// then fail on an argument it never mentioned. Building it here, under the
    /// lock and before any test mutates the environment, removes the ordering
    /// dependency entirely.
    pub(super) fn initialise_command_tree() {
        let _ = super::THOTH.get_name();
    }
}

/// `THOTH-GQL-OPS-02` — the mutation-guard mode-control path.
///
/// Every row of the specification's compatibility matrix is pinned by its own
/// test, on the **production-applicable** command path (`init`, the image's
/// default command). The whole module is compiled and run in both profiles:
/// `cargo test` exercises the debug profile and `cargo test --release` the
/// release profile. That matters, because the defect this task fixes was
/// profile-dependent — in pinned `clap_builder` 4.6.0 `ArgMatches::verify_arg`
/// rejects an unregistered argument only under `cfg(debug_assertions)`, so
/// reading an unregistered `mutation-guard-mode` panicked in a debug build and
/// silently resolved the fallback `OFF` in a release build.
///
/// Two access surfaces are exercised, because `clap`'s `Arg::env()` captures the
/// environment value when the `Arg` is **constructed**, and the commands are
/// `lazy_static` — so a running process reads the variable exactly once, which
/// is correct for the binary but means in-process mutation cannot vary it
/// across tests:
///
/// ```text
/// the real INIT command   driven by argv, and asserted to register the
///                         argument and to declare the OFF default
/// a freshly built command driven by THOTH_GRAPHQL_MUTATION_GUARD_MODE,
///                         using the same arguments::mutation_guard_mode()
/// ```
///
/// The environment path is additionally verified end-to-end against real
/// release and debug binaries in the manual verification, which is how
/// production consumes it.
#[cfg(test)]
mod mutation_guard_mode_on_init {
    use super::*;
    use clap::{ArgMatches, Command};
    use std::cell::{Cell, RefCell};
    use std::env::{remove_var, set_var, var_os};
    use std::ffi::OsString;
    use std::sync::MutexGuard;
    use thoth::api::graphql::MutationGuardMode;

    const MODE_ENV: &str = "THOTH_GRAPHQL_MUTATION_GUARD_MODE";

    /// The environment is process-global, and more than one control-argument
    /// module drives it. Serialise every test that mutates it, through the one
    /// shared lock.
    use super::test_env_lock::ENV_LOCK;

    /// Sets `THOTH_GRAPHQL_MUTATION_GUARD_MODE` for the life of the guard and
    /// restores the previous value — or its absence — on drop.
    struct ModeEnv {
        _lock: MutexGuard<'static, ()>,
        previous: Option<OsString>,
    }

    impl ModeEnv {
        fn set(value: Option<&str>) -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            super::test_env_lock::initialise_command_tree();
            let previous = var_os(MODE_ENV);
            match value {
                Some(value) => set_var(MODE_ENV, value),
                None => remove_var(MODE_ENV),
            }
            Self {
                _lock: lock,
                previous,
            }
        }
    }

    impl Drop for ModeEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(previous) => set_var(MODE_ENV, previous),
                None => remove_var(MODE_ENV),
            }
        }
    }

    // --- surface 1: the real `init` command, driven by argv -----------------

    /// Parses `thoth init` through the real command tree and returns the `init`
    /// sub-matches.
    fn parse_init(extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth", "init"];
        argv.extend_from_slice(extra);
        let matches = THOTH.clone().try_get_matches_from(argv)?;
        Ok(matches
            .subcommand_matches("init")
            .expect("`init` sub-matches")
            .clone())
    }

    /// The effective mode on the production-applicable path, resolved through
    /// the **same** accessor the running server uses. In a debug build this
    /// panics if `init` does not register the argument, which is precisely the
    /// regression being guarded against.
    fn mode_on_init(extra: &[&str]) -> MutationGuardMode {
        commands::start::mutation_guard_mode(&parse_init(extra).expect("`init` should parse"))
            .expect("mode should resolve")
    }

    // --- surface 2: a fresh command, driven by the environment variable -----

    /// Builds a command carrying the very same argument definition `init`
    /// registers, constructed *now* so it observes the current environment.
    fn parse_fresh() -> Result<ArgMatches, clap::Error> {
        Command::new("init")
            .no_binary_name(true)
            .arg(arguments::mutation_guard_mode())
            .try_get_matches_from::<_, &str>([])
    }

    fn mode_from_env() -> MutationGuardMode {
        commands::start::mutation_guard_mode(&parse_fresh().expect("should parse"))
            .expect("mode should resolve")
    }

    // --- compatibility matrix: one test per row, both surfaces --------------

    #[test]
    fn unset_yields_off() {
        let _env = ModeEnv::set(None);
        assert_eq!(mode_from_env(), MutationGuardMode::Off);
    }

    #[test]
    fn off_yields_off() {
        let _env = ModeEnv::set(Some("OFF"));
        assert_eq!(mode_from_env(), MutationGuardMode::Off);
        assert_eq!(
            mode_on_init(&["--mutation-guard-mode", "OFF"]),
            MutationGuardMode::Off
        );
    }

    #[test]
    fn observe_yields_observe_and_never_off() {
        let _env = ModeEnv::set(Some("OBSERVE"));
        for mode in [
            mode_from_env(),
            mode_on_init(&["--mutation-guard-mode", "OBSERVE"]),
        ] {
            assert_eq!(mode, MutationGuardMode::Observe);
            assert_ne!(
                mode,
                MutationGuardMode::Off,
                "OBSERVE must never be silently ignored on the init path"
            );
        }
    }

    #[test]
    fn enforce_yields_enforce_and_never_off() {
        let _env = ModeEnv::set(Some("ENFORCE"));
        for mode in [
            mode_from_env(),
            mode_on_init(&["--mutation-guard-mode", "ENFORCE"]),
        ] {
            assert_eq!(mode, MutationGuardMode::Enforce);
            assert_ne!(
                mode,
                MutationGuardMode::Off,
                "ENFORCE must never be silently ignored on the init path"
            );
        }
    }

    #[test]
    fn invalid_value_fails_startup_and_is_never_coerced_to_off() {
        let _env = ModeEnv::set(Some("SOMETHING_ELSE"));

        let from_env = parse_fresh().expect_err("an invalid environment value must fail parsing");
        assert_eq!(from_env.kind(), clap::error::ErrorKind::InvalidValue);

        let from_argv = parse_init(&["--mutation-guard-mode", "SOMETHING_ELSE"])
            .expect_err("an invalid command-line value must fail parsing");
        assert_eq!(from_argv.kind(), clap::error::ErrorKind::InvalidValue);

        // Parsing fails, so no mode is produced at all — least of all a
        // silently coerced `Off`.
        assert!(parse_fresh().is_err());
        assert!(parse_init(&["--mutation-guard-mode", "SOMETHING_ELSE"]).is_err());
    }

    // --- direct regression tests for the exact defect -----------------------

    #[test]
    fn init_registers_the_mutation_guard_mode_argument() {
        assert!(
            commands::INIT
                .get_arguments()
                .any(|arg| arg.get_id() == "mutation-guard-mode"),
            "init must register mutation-guard-mode: dispatching into the \
             graphql-api handler without it silently ignored the configured mode"
        );
    }

    #[test]
    fn init_binds_the_documented_environment_variable_and_off_default() {
        let arg = commands::INIT
            .get_arguments()
            .find(|arg| arg.get_id() == "mutation-guard-mode")
            .expect("mutation-guard-mode on init");
        assert_eq!(arg.get_env().and_then(|env| env.to_str()), Some(MODE_ENV));
        assert_eq!(
            arg.get_default_values(),
            ["OFF"],
            "the declared default must remain OFF, so an absent value yields Off"
        );
    }

    #[test]
    fn resolving_the_mode_on_init_does_not_panic_in_this_profile() {
        let _lock = super::test_env_lock::hold();
        // In a debug build an unregistered argument makes `get_one` panic; in a
        // release build it silently yields the fallback. Running this in both
        // profiles pins both halves of the old divergence.
        assert_eq!(
            mode_on_init(&["--mutation-guard-mode", "OBSERVE"]),
            MutationGuardMode::Observe
        );
    }

    // --- existing behaviour that must not move ------------------------------

    #[test]
    fn start_graphql_api_behaviour_is_unchanged() {
        let _lock = super::test_env_lock::hold();
        let matches = THOTH
            .clone()
            .try_get_matches_from([
                "thoth",
                "start",
                "graphql-api",
                "--mutation-guard-mode",
                "OBSERVE",
            ])
            .expect("`start graphql-api` should parse");
        let arguments = matches
            .subcommand_matches("start")
            .and_then(|start| start.subcommand_matches("graphql-api"))
            .expect("graphql-api sub-matches");
        assert_eq!(
            commands::start::mutation_guard_mode(arguments).expect("mode should resolve"),
            MutationGuardMode::Observe
        );
    }

    #[test]
    fn every_other_init_argument_keeps_its_binding() {
        // Names, environment bindings and defaults of the pre-existing `init`
        // arguments, pinned so this task cannot have disturbed them.
        let expected: [(&str, Option<&str>, &[&str]); 11] = [
            ("db", Some("DATABASE_URL"), &[]),
            ("host", Some("GRAPHQL_API_HOST"), &["0.0.0.0"]),
            ("port", Some("GRAPHQL_API_PORT"), &["8000"]),
            ("threads", Some("GRAPHQL_API_THREADS"), &["5"]),
            ("keep-alive", Some("GRAPHQL_API_KEEP_ALIVE"), &["5"]),
            (
                "gql-url",
                Some("THOTH_GRAPHQL_API"),
                &["http://localhost:8000"],
            ),
            ("key", Some("PRIVATE_KEY"), &[]),
            (
                "zitadel-url",
                Some("ZITADEL_URL"),
                &["http://localhost:8282"],
            ),
            ("aws-access-key-id", Some("AWS_ACCESS_KEY_ID"), &[]),
            ("aws-secret-access-key", Some("AWS_SECRET_ACCESS_KEY"), &[]),
            ("aws-region", Some("AWS_REGION"), &[]),
        ];
        for (id, env, defaults) in expected {
            let arg = commands::INIT
                .get_arguments()
                .find(|arg| arg.get_id() == id)
                .unwrap_or_else(|| panic!("init must still declare `{id}`"));
            assert_eq!(
                arg.get_env().and_then(|value| value.to_str()),
                env,
                "environment binding of `{id}`"
            );
            assert_eq!(
                arg.get_default_values(),
                defaults,
                "default value of `{id}`"
            );
        }
    }

    // --- init ordering and failure behaviour --------------------------------

    #[test]
    fn init_runs_migrations_before_starting_the_api() {
        let order = RefCell::new(Vec::new());
        commands::run_init(
            || {
                order.borrow_mut().push("migrations");
                Ok(())
            },
            || {
                order.borrow_mut().push("api");
                Ok(())
            },
        )
        .expect("init should succeed when both steps succeed");
        assert_eq!(order.into_inner(), ["migrations", "api"]);
    }

    #[test]
    fn a_migration_failure_aborts_startup_and_the_api_never_starts() {
        let api_started = Cell::new(false);
        let result = commands::run_init(
            || Err(thoth::errors::ThothError::InternalError("boom".to_string())),
            || {
                api_started.set(true);
                Ok(())
            },
        );
        assert!(result.is_err(), "a migration failure must abort startup");
        assert!(
            !api_started.get(),
            "the API must not start after a failed migration"
        );
    }

    // --- security -----------------------------------------------------------

    #[test]
    fn an_invalid_mode_error_leaks_no_secret_bearing_value() {
        // The guard mode is not itself sensitive, but the failure is raised from
        // a command whose other arguments bind secret-bearing variables. No
        // *value* of any of them may appear in the rendered error.
        let secrets = [
            ("DATABASE_URL", "postgres://sentinel-db-value"),
            ("PRIVATE_KEY", "sentinel-private-key-value"),
            ("AWS_SECRET_ACCESS_KEY", "sentinel-aws-secret-value"),
        ];
        let _env = ModeEnv::set(Some("SOMETHING_ELSE"));
        let restore: Vec<_> = secrets
            .iter()
            .map(|(name, value)| {
                let previous = var_os(name);
                set_var(name, value);
                (*name, previous)
            })
            .collect();

        let rendered = parse_init(&["--mutation-guard-mode", "SOMETHING_ELSE"])
            .expect_err("an invalid mode must fail parsing")
            .to_string();

        for (name, previous) in restore {
            match previous {
                Some(previous) => set_var(name, previous),
                None => remove_var(name),
            }
        }

        for (name, value) in secrets {
            assert!(
                !rendered.contains(value),
                "the invalid-mode error leaked the value bound to `{name}`"
            );
        }
        assert!(
            rendered.contains("SOMETHING_ELSE"),
            "the error should name the rejected mode"
        );
    }
}

/// THOTH-ASYNC-01-RETIRE-01 (B3) section 5 — the retired legacy job-creation
/// control.
///
/// The `BE-04` startup flag is gone from every command path. `clap` reads an
/// environment variable only through a defined argument, so a stale variable
/// left in a task definition is ignored and cannot stop a task from starting,
/// while an explicit command-line flag fails parsing as an unknown argument.
#[cfg(test)]
mod legacy_job_creation_flag_retired {
    use super::*;
    use clap::Command;
    use std::env::{remove_var, set_var, var_os};
    use std::ffi::OsString;
    use std::sync::MutexGuard;

    /// The retired variable's name (allow-listed in the legacy-job audit).
    const RETIRED_ENV: &str = "THOTH_DISTRIBUTION_JOB_CREATION";
    const RETIRED_FLAG: &str = "--distribution-job-creation";
    const DB: [&str; 2] = ["--database-url", "postgres://localhost/x"];

    use super::test_env_lock::ENV_LOCK;

    /// Sets the retired variable for the guard's lifetime under the shared
    /// environment lock, and restores the previous value on drop.
    struct StaleEnv {
        _lock: MutexGuard<'static, ()>,
        previous: Option<OsString>,
    }

    impl StaleEnv {
        fn set(value: &str) -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            super::test_env_lock::initialise_command_tree();
            let previous = var_os(RETIRED_ENV);
            set_var(RETIRED_ENV, value);
            Self {
                _lock: lock,
                previous,
            }
        }
    }

    impl Drop for StaleEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(previous) => set_var(RETIRED_ENV, previous),
                None => remove_var(RETIRED_ENV),
            }
        }
    }

    /// Every production command path that used to register the flag, plus
    /// `start worker`, as complete argument vectors that parse today.
    fn command_paths() -> Vec<Vec<&'static str>> {
        vec![
            vec!["thoth", "init", DB[0], DB[1]],
            vec!["thoth", "start", "graphql-api", DB[0], DB[1]],
            vec!["thoth", "start", "worker", DB[0], DB[1]],
            vec![
                "thoth",
                "publisher-services",
                "migration-backfill",
                "dry-run",
                DB[0],
                DB[1],
                "--manifest",
                "m.json",
                "--plan-out",
                "p.json",
                "--report-out",
                "r.json",
            ],
            vec![
                "thoth",
                "publisher-services",
                "migration-backfill",
                "apply",
                DB[0],
                DB[1],
                "--manifest",
                "m.json",
                "--plan",
                "p.json",
                "--expected-plan-sha256",
                "abc",
                "--report-out",
                "r.json",
                "--execution-mode",
                "disposable",
            ],
        ]
    }

    fn walk<'a>(command: &'a Command, out: &mut Vec<&'a Command>) {
        out.push(command);
        for sub in command.get_subcommands() {
            walk(sub, out);
        }
    }

    #[test]
    fn no_command_registers_the_retired_flag_or_variable() {
        let _lock = super::test_env_lock::hold();
        let mut all = Vec::new();
        walk(&THOTH, &mut all);
        for command in all {
            for arg in command.get_arguments() {
                assert_ne!(
                    arg.get_long(),
                    Some(&RETIRED_FLAG[2..]),
                    "`{}` still registers the retired flag",
                    command.get_name()
                );
                assert_ne!(
                    arg.get_env().and_then(|value| value.to_str()),
                    Some(RETIRED_ENV),
                    "`{}` still binds the retired variable",
                    command.get_name()
                );
            }
        }
    }

    #[test]
    fn a_stale_environment_variable_is_ignored_on_every_path() {
        for value in ["ON", "OFF", "not-a-value"] {
            let _env = StaleEnv::set(value);
            for argv in command_paths() {
                THOTH
                    .clone()
                    .try_get_matches_from(&argv)
                    .unwrap_or_else(|error| panic!("{argv:?} with a stale {value}: {error}"));
            }
        }
    }

    #[test]
    fn the_explicit_flag_fails_parsing_on_every_path() {
        let _lock = super::test_env_lock::hold();
        for argv in command_paths() {
            let mut argv = argv;
            argv.extend_from_slice(&[RETIRED_FLAG, "OFF"]);
            let error = THOTH
                .clone()
                .try_get_matches_from(&argv)
                .expect_err("the retired flag must be an unknown argument");
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::UnknownArgument,
                "{argv:?}"
            );
        }
    }

    #[test]
    fn the_dry_run_production_flag_is_still_accepted() {
        let _lock = super::test_env_lock::hold();
        let mut argv = command_paths()[3].clone();
        argv.push("--production");
        THOTH
            .clone()
            .try_get_matches_from(&argv)
            .expect("`--production` stays accepted as a no-op");
    }
}

/// `MET-WP4-WIDGET-01` — the public widget read's switch control path.
///
/// The same matrix as the two controls above, applied to `THOTH_METRIC_WIDGET`,
/// for the same reason: the `graphql-api` handler reads it and both production
/// command paths (`start graphql-api` and `init`, the image's default command)
/// dispatch into that handler. The module runs in both profiles.
///
/// `OFF` is the merged default and is asserted as a declared property of the
/// argument, not only as a resolved value.
#[cfg(test)]
mod metric_widget_control {
    use super::*;
    use clap::{ArgMatches, Command};
    use std::env::{remove_var, set_var, var_os};
    use std::ffi::OsString;
    use std::sync::MutexGuard;
    use thoth::api::model::metric_widget::MetricWidgetSwitch;

    const WIDGET_ENV: &str = "THOTH_METRIC_WIDGET";

    /// Shared with the other control modules: all parse the same command tree.
    use super::test_env_lock::ENV_LOCK;

    struct WidgetEnv {
        _lock: MutexGuard<'static, ()>,
        previous: Option<OsString>,
    }

    impl WidgetEnv {
        fn set(value: Option<&str>) -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            super::test_env_lock::initialise_command_tree();
            let previous = var_os(WIDGET_ENV);
            match value {
                Some(value) => set_var(WIDGET_ENV, value),
                None => remove_var(WIDGET_ENV),
            }
            Self {
                _lock: lock,
                previous,
            }
        }
    }

    impl Drop for WidgetEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(previous) => set_var(WIDGET_ENV, previous),
                None => remove_var(WIDGET_ENV),
            }
        }
    }

    fn parse_init(extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth", "init"];
        argv.extend_from_slice(extra);
        let matches = THOTH.clone().try_get_matches_from(argv)?;
        Ok(matches
            .subcommand_matches("init")
            .expect("`init` sub-matches")
            .clone())
    }

    fn switch_on_init(extra: &[&str]) -> MetricWidgetSwitch {
        commands::start::metric_widget(&parse_init(extra).expect("`init` should parse"))
            .expect("setting should resolve")
    }

    fn parse_start(extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth", "start", "graphql-api"];
        argv.extend_from_slice(extra);
        let matches = THOTH.clone().try_get_matches_from(argv)?;
        Ok(matches
            .subcommand_matches("start")
            .and_then(|start| start.subcommand_matches("graphql-api"))
            .expect("graphql-api sub-matches")
            .clone())
    }

    fn switch_on_start(extra: &[&str]) -> MetricWidgetSwitch {
        commands::start::metric_widget(
            &parse_start(extra).expect("`start graphql-api` should parse"),
        )
        .expect("setting should resolve")
    }

    fn parse_fresh() -> Result<ArgMatches, clap::Error> {
        Command::new("init")
            .no_binary_name(true)
            .arg(arguments::metric_widget())
            .try_get_matches_from::<_, &str>([])
    }

    fn switch_from_env() -> MetricWidgetSwitch {
        commands::start::metric_widget(&parse_fresh().expect("should parse"))
            .expect("setting should resolve")
    }

    fn registered(command: &Command) -> Option<&clap::Arg> {
        command
            .get_arguments()
            .find(|arg| arg.get_id() == "metric-widget")
    }

    fn graphql_api() -> &'static Command {
        commands::start::COMMAND
            .get_subcommands()
            .find(|command| command.get_name() == "graphql-api")
            .expect("start must declare graphql-api")
    }

    #[test]
    fn unset_yields_off() {
        let _env = WidgetEnv::set(None);
        assert_eq!(switch_from_env(), MetricWidgetSwitch::Off);
        assert_eq!(switch_on_init(&[]), MetricWidgetSwitch::Off);
        assert_eq!(switch_on_start(&[]), MetricWidgetSwitch::Off);
    }

    #[test]
    fn off_yields_off_on_both_production_paths() {
        let _env = WidgetEnv::set(Some("OFF"));
        assert_eq!(switch_from_env(), MetricWidgetSwitch::Off);
        assert_eq!(
            switch_on_init(&["--metric-widget", "OFF"]),
            MetricWidgetSwitch::Off
        );
        assert_eq!(
            switch_on_start(&["--metric-widget", "OFF"]),
            MetricWidgetSwitch::Off
        );
    }

    #[test]
    fn on_yields_on_on_both_production_paths() {
        let _env = WidgetEnv::set(Some("ON"));
        for resolved in [
            switch_from_env(),
            switch_on_init(&["--metric-widget", "ON"]),
            switch_on_start(&["--metric-widget", "ON"]),
        ] {
            assert_eq!(resolved, MetricWidgetSwitch::On);
        }
    }

    #[test]
    fn an_invalid_value_fails_startup_and_is_never_coerced() {
        let _env = WidgetEnv::set(Some("MAYBE"));
        let from_env = parse_fresh().expect_err("an invalid environment value must fail parsing");
        assert_eq!(from_env.kind(), clap::error::ErrorKind::InvalidValue);
        for command_line in [
            parse_init(&["--metric-widget", "MAYBE"]),
            parse_start(&["--metric-widget", "MAYBE"]),
        ] {
            let error = command_line.expect_err("an invalid command-line value must fail parsing");
            assert_eq!(error.kind(), clap::error::ErrorKind::InvalidValue);
        }
    }

    #[test]
    fn the_typed_parser_accepts_exactly_off_and_on() {
        assert_eq!(
            "OFF".parse::<MetricWidgetSwitch>(),
            Ok(MetricWidgetSwitch::Off)
        );
        assert_eq!(
            "ON".parse::<MetricWidgetSwitch>(),
            Ok(MetricWidgetSwitch::On)
        );
        for invalid in ["", "off", "on", "true", "1", "ENABLED", "OFF "] {
            assert!(
                invalid.parse::<MetricWidgetSwitch>().is_err(),
                "`{invalid}` must not parse"
            );
        }
        assert_eq!(MetricWidgetSwitch::default(), MetricWidgetSwitch::Off);
        assert_eq!(MetricWidgetSwitch::Off.to_string(), "OFF");
        assert_eq!(MetricWidgetSwitch::On.to_string(), "ON");
    }

    #[test]
    fn both_production_command_paths_register_the_argument() {
        assert!(
            registered(&commands::INIT).is_some(),
            "init must register metric-widget: it dispatches into the graphql-api \
             handler, which reads it"
        );
        assert!(
            registered(graphql_api()).is_some(),
            "start graphql-api must register metric-widget"
        );
    }

    #[test]
    fn both_paths_bind_the_documented_variable_and_the_off_default() {
        for argument in [
            registered(&commands::INIT).expect("metric-widget on init"),
            registered(graphql_api()).expect("metric-widget on start graphql-api"),
        ] {
            assert_eq!(
                argument.get_env().and_then(|env| env.to_str()),
                Some(WIDGET_ENV)
            );
            assert_eq!(
                argument.get_default_values(),
                ["OFF"],
                "the declared default must remain OFF, so the merged state is inactive"
            );
        }
    }

    #[test]
    fn resolving_the_setting_does_not_panic_in_this_profile() {
        let _lock = super::test_env_lock::hold();
        assert_eq!(
            switch_on_init(&["--metric-widget", "ON"]),
            MetricWidgetSwitch::On
        );
        assert_eq!(
            switch_on_start(&["--metric-widget", "ON"]),
            MetricWidgetSwitch::On
        );
    }

    #[test]
    fn the_other_controls_are_untouched() {
        let arg = commands::INIT
            .get_arguments()
            .find(|arg| arg.get_id() == "mutation-guard-mode")
            .expect("control on init");
        assert_eq!(
            arg.get_env().and_then(|value| value.to_str()),
            Some("THOTH_GRAPHQL_MUTATION_GUARD_MODE")
        );
        assert_eq!(arg.get_default_values(), ["OFF"]);
    }
}

/// THOTH-ASYNC-01-WORKER-01 W26: the `thoth start worker` and `thoth worker
/// health` command surfaces.
#[cfg(test)]
mod worker_command {
    use super::*;
    use std::env::{remove_var, set_var, var_os};
    use std::ffi::OsString;

    const DATABASE_ENV: &str = "DATABASE_URL";
    const SENTINEL: &str = "postgres://w26-sentinel-user:w26-sentinel-secret@w26-sentinel-host/db";

    /// `DATABASE_URL` set to the sentinel; the previous value comes back on
    /// drop. Only built while the shared environment lock is held.
    struct DatabaseEnv {
        previous: Option<OsString>,
    }

    impl DatabaseEnv {
        fn set(value: &str) -> DatabaseEnv {
            let previous = var_os(DATABASE_ENV);
            set_var(DATABASE_ENV, value);
            DatabaseEnv { previous }
        }
    }

    impl Drop for DatabaseEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(previous) => set_var(DATABASE_ENV, previous),
                None => remove_var(DATABASE_ENV),
            }
        }
    }

    fn subcommand<'a>(parent: &'a clap::Command, name: &str) -> &'a clap::Command {
        parent
            .get_subcommands()
            .find(|command| command.get_name() == name)
            .unwrap_or_else(|| panic!("subcommand {name}"))
    }

    fn argument_ids(command: &clap::Command) -> Vec<String> {
        let mut ids: Vec<String> = command
            .get_arguments()
            .map(|arg| arg.get_id().to_string())
            .filter(|id| id != "help" && id != "version")
            .collect();
        ids.sort();
        ids
    }

    fn env_of(command: &clap::Command, id: &str) -> Option<String> {
        command
            .get_arguments()
            .find(|arg| arg.get_id() == id)
            .and_then(|arg| arg.get_env())
            .map(|env| env.to_string_lossy().into_owned())
    }

    fn default_of(command: &clap::Command, id: &str) -> Vec<String> {
        command
            .get_arguments()
            .find(|arg| arg.get_id() == id)
            .map(|arg| {
                arg.get_default_values()
                    .iter()
                    .map(|value| value.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn start_worker_has_exactly_the_section_4_arguments() {
        let _lock = super::test_env_lock::hold();
        let worker = subcommand(subcommand(&THOTH, "start"), "worker");
        let mut expected = vec![
            "db",
            "worker-name",
            "kinds",
            "capabilities",
            "slots",
            "poll-seconds",
            "shutdown-grace-seconds",
            "liveness-file",
        ];
        expected.sort();
        assert_eq!(argument_ids(worker), expected);
        for arg in worker.get_arguments() {
            let id = arg.get_id().as_str();
            assert!(!id.starts_with("aws"), "{id}");
            assert_ne!(id, "key");
        }
        for (id, env, default) in [
            ("db", DATABASE_ENV, None),
            ("worker-name", "ASYNC_WORKER_NAME", Some("thoth-worker")),
            ("kinds", "ASYNC_WORKER_KINDS", Some("")),
            ("capabilities", "ASYNC_WORKER_CAPABILITIES", Some("")),
            ("slots", "ASYNC_WORKER_SLOTS", Some("4")),
            ("poll-seconds", "ASYNC_WORKER_POLL_SECONDS", Some("5")),
            (
                "shutdown-grace-seconds",
                "ASYNC_WORKER_SHUTDOWN_GRACE_SECONDS",
                Some("20"),
            ),
            (
                "liveness-file",
                "ASYNC_WORKER_LIVENESS_FILE",
                Some("/tmp/thoth-worker-liveness"),
            ),
        ] {
            assert_eq!(env_of(worker, id).as_deref(), Some(env), "{id}");
            let defaults = default_of(worker, id);
            assert_eq!(defaults.first().map(String::as_str), default, "{id}");
            let arg = worker
                .get_arguments()
                .find(|arg| arg.get_id() == id)
                .expect("argument");
            assert_eq!(
                arg.get_long(),
                Some(if id == "db" { "database-url" } else { id })
            );
        }
        let db = worker
            .get_arguments()
            .find(|arg| arg.get_id() == "db")
            .expect("db");
        assert!(db.is_hide_env_values_set());
    }

    #[test]
    fn start_worker_help_never_prints_the_database_url() {
        let _lock = super::test_env_lock::hold();
        let _env = DatabaseEnv::set(SENTINEL);
        // Built after the variable is set, because clap reads an argument's
        // environment value when the argument is constructed.
        let help = commands::start::worker_command()
            .render_long_help()
            .to_string();
        assert!(help.contains("DATABASE_URL"));
        assert!(!help.contains("w26-sentinel"), "{help}");
        // Control: the shared argument without the call-site setting would
        // print it, so the check above can fail.
        let control = clap::Command::new("control")
            .arg(arguments::database())
            .render_long_help()
            .to_string();
        assert!(control.contains("w26-sentinel"));
    }

    #[test]
    fn the_shared_database_argument_is_unchanged_for_the_other_commands() {
        let _lock = super::test_env_lock::hold();
        let shared = arguments::database();
        assert!(!shared.is_hide_env_values_set());
        assert_eq!(shared.get_long(), Some("database-url"));
        assert_eq!(shared.get_short(), Some('D'));
        assert_eq!(
            shared
                .get_env()
                .map(|env| env.to_string_lossy().into_owned()),
            Some(DATABASE_ENV.to_string())
        );
        let start = subcommand(&THOTH, "start");
        for command in [
            subcommand(start, "graphql-api"),
            &*commands::INIT,
            &*commands::MIGRATE,
        ] {
            let db = command
                .get_arguments()
                .find(|arg| arg.get_id() == "db")
                .expect("db");
            assert!(!db.is_hide_env_values_set(), "{}", command.get_name());
            assert_eq!(db.get_env(), shared.get_env());
        }
    }

    #[test]
    fn worker_health_has_its_two_arguments() {
        let _lock = super::test_env_lock::hold();
        let health = subcommand(subcommand(&THOTH, "worker"), "health");
        assert_eq!(
            argument_ids(health),
            vec!["liveness-file".to_string(), "max-age-seconds".to_string()]
        );
        assert_eq!(
            env_of(health, "liveness-file").as_deref(),
            Some("ASYNC_WORKER_LIVENESS_FILE")
        );
        assert_eq!(
            env_of(health, "max-age-seconds").as_deref(),
            Some("ASYNC_WORKER_HEALTH_MAX_AGE_SECONDS")
        );
        assert_eq!(default_of(health, "max-age-seconds"), vec!["60"]);
        assert_eq!(
            default_of(health, "liveness-file"),
            vec!["/tmp/thoth-worker-liveness"]
        );
    }

    #[test]
    fn worker_health_answers_1_for_a_missing_liveness_file() {
        let _lock = super::test_env_lock::hold();
        let matches = THOTH
            .clone()
            .try_get_matches_from([
                "thoth",
                "worker",
                "health",
                "--liveness-file",
                "/nonexistent-w26-dir/liveness",
                "--max-age-seconds",
                "60",
            ])
            .expect("parse");
        let (_, worker) = matches.subcommand().expect("worker");
        let (_, health) = worker.subcommand().expect("health");
        assert_eq!(commands::worker::health(health), 1);
    }
}

/// `MET-WP4-MONTH-01` — the monthly serving switch's control path.
///
/// The same matrix as the widget switch's control above, applied to
/// `THOTH_METRIC_MONTH_SERVING`,
/// for the same reason: the `graphql-api` handler reads it and both production
/// command paths (`start graphql-api` and `init`, the image's default command)
/// dispatch into that handler. The module runs in both profiles.
///
/// `OFF` is the merged default and is asserted as a declared property of the
/// argument, not only as a resolved value.
#[cfg(test)]
mod metric_month_serving_control {
    use super::*;
    use clap::{ArgMatches, Command};
    use std::env::{remove_var, set_var, var_os};
    use std::ffi::OsString;
    use std::sync::MutexGuard;
    use thoth::api::model::metric_dashboard::MetricMonthServing;

    const SERVING_ENV: &str = "THOTH_METRIC_MONTH_SERVING";

    /// Shared with the other control modules: all parse the same command tree.
    use super::test_env_lock::ENV_LOCK;

    struct ServingEnv {
        _lock: MutexGuard<'static, ()>,
        previous: Option<OsString>,
    }

    impl ServingEnv {
        fn set(value: Option<&str>) -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            super::test_env_lock::initialise_command_tree();
            let previous = var_os(SERVING_ENV);
            match value {
                Some(value) => set_var(SERVING_ENV, value),
                None => remove_var(SERVING_ENV),
            }
            Self {
                _lock: lock,
                previous,
            }
        }
    }

    impl Drop for ServingEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(previous) => set_var(SERVING_ENV, previous),
                None => remove_var(SERVING_ENV),
            }
        }
    }

    fn parse_init(extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth", "init"];
        argv.extend_from_slice(extra);
        let matches = THOTH.clone().try_get_matches_from(argv)?;
        Ok(matches
            .subcommand_matches("init")
            .expect("`init` sub-matches")
            .clone())
    }

    fn switch_on_init(extra: &[&str]) -> MetricMonthServing {
        commands::start::metric_month_serving(&parse_init(extra).expect("`init` should parse"))
            .expect("setting should resolve")
    }

    fn parse_start(extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth", "start", "graphql-api"];
        argv.extend_from_slice(extra);
        let matches = THOTH.clone().try_get_matches_from(argv)?;
        Ok(matches
            .subcommand_matches("start")
            .and_then(|start| start.subcommand_matches("graphql-api"))
            .expect("graphql-api sub-matches")
            .clone())
    }

    fn switch_on_start(extra: &[&str]) -> MetricMonthServing {
        commands::start::metric_month_serving(
            &parse_start(extra).expect("`start graphql-api` should parse"),
        )
        .expect("setting should resolve")
    }

    fn parse_fresh() -> Result<ArgMatches, clap::Error> {
        Command::new("init")
            .no_binary_name(true)
            .arg(arguments::metric_month_serving())
            .try_get_matches_from::<_, &str>([])
    }

    fn switch_from_env() -> MetricMonthServing {
        commands::start::metric_month_serving(&parse_fresh().expect("should parse"))
            .expect("setting should resolve")
    }

    fn registered(command: &Command) -> Option<&clap::Arg> {
        command
            .get_arguments()
            .find(|arg| arg.get_id() == "metric-month-serving")
    }

    fn graphql_api() -> &'static Command {
        commands::start::COMMAND
            .get_subcommands()
            .find(|command| command.get_name() == "graphql-api")
            .expect("start must declare graphql-api")
    }

    #[test]
    fn unset_yields_off() {
        let _env = ServingEnv::set(None);
        assert_eq!(switch_from_env(), MetricMonthServing::Off);
        assert_eq!(switch_on_init(&[]), MetricMonthServing::Off);
        assert_eq!(switch_on_start(&[]), MetricMonthServing::Off);
    }

    #[test]
    fn off_yields_off_on_both_production_paths() {
        let _env = ServingEnv::set(Some("OFF"));
        assert_eq!(switch_from_env(), MetricMonthServing::Off);
        assert_eq!(
            switch_on_init(&["--metric-month-serving", "OFF"]),
            MetricMonthServing::Off
        );
        assert_eq!(
            switch_on_start(&["--metric-month-serving", "OFF"]),
            MetricMonthServing::Off
        );
    }

    #[test]
    fn on_yields_on_on_both_production_paths() {
        let _env = ServingEnv::set(Some("ON"));
        for resolved in [
            switch_from_env(),
            switch_on_init(&["--metric-month-serving", "ON"]),
            switch_on_start(&["--metric-month-serving", "ON"]),
        ] {
            assert_eq!(resolved, MetricMonthServing::On);
        }
    }

    #[test]
    fn an_invalid_value_fails_startup_and_is_never_coerced() {
        let _env = ServingEnv::set(Some("MAYBE"));
        let from_env = parse_fresh().expect_err("an invalid environment value must fail parsing");
        assert_eq!(from_env.kind(), clap::error::ErrorKind::InvalidValue);
        for command_line in [
            parse_init(&["--metric-month-serving", "MAYBE"]),
            parse_start(&["--metric-month-serving", "MAYBE"]),
        ] {
            let error = command_line.expect_err("an invalid command-line value must fail parsing");
            assert_eq!(error.kind(), clap::error::ErrorKind::InvalidValue);
        }
    }

    #[test]
    fn the_typed_parser_accepts_exactly_off_and_on() {
        assert_eq!(
            "OFF".parse::<MetricMonthServing>(),
            Ok(MetricMonthServing::Off)
        );
        assert_eq!(
            "ON".parse::<MetricMonthServing>(),
            Ok(MetricMonthServing::On)
        );
        for invalid in ["", "off", "on", "true", "1", "ENABLED", "OFF "] {
            assert!(
                invalid.parse::<MetricMonthServing>().is_err(),
                "`{invalid}` must not parse"
            );
        }
        assert_eq!(MetricMonthServing::default(), MetricMonthServing::Off);
        assert_eq!(MetricMonthServing::Off.to_string(), "OFF");
        assert_eq!(MetricMonthServing::On.to_string(), "ON");
    }

    #[test]
    fn both_production_command_paths_register_the_argument() {
        assert!(
            registered(&commands::INIT).is_some(),
            "init must register metric-month-serving: it dispatches into the graphql-api \
             handler, which reads it"
        );
        assert!(
            registered(graphql_api()).is_some(),
            "start graphql-api must register metric-month-serving"
        );
    }

    #[test]
    fn both_paths_bind_the_documented_variable_and_the_off_default() {
        for argument in [
            registered(&commands::INIT).expect("metric-month-serving on init"),
            registered(graphql_api()).expect("metric-month-serving on start graphql-api"),
        ] {
            assert_eq!(
                argument.get_env().and_then(|env| env.to_str()),
                Some(SERVING_ENV)
            );
            assert_eq!(
                argument.get_default_values(),
                ["OFF"],
                "the declared default must remain OFF, so the merged state is inactive"
            );
        }
    }

    #[test]
    fn resolving_the_setting_does_not_panic_in_this_profile() {
        let _lock = super::test_env_lock::hold();
        assert_eq!(
            switch_on_init(&["--metric-month-serving", "ON"]),
            MetricMonthServing::On
        );
        assert_eq!(
            switch_on_start(&["--metric-month-serving", "ON"]),
            MetricMonthServing::On
        );
    }

    #[test]
    fn the_other_controls_are_untouched() {
        for (id, env) in [
            ("mutation-guard-mode", "THOTH_GRAPHQL_MUTATION_GUARD_MODE"),
            ("metric-widget", "THOTH_METRIC_WIDGET"),
        ] {
            let arg = commands::INIT
                .get_arguments()
                .find(|arg| arg.get_id() == id)
                .expect("control on init");
            assert_eq!(arg.get_env().and_then(|value| value.to_str()), Some(env));
            assert_eq!(arg.get_default_values(), ["OFF"]);
        }
    }
}

/// Control evidence for `THOTH_METRIC_CITATIONS_SERVING` (`CITATIONS-01`),
/// which both production command paths (`start graphql-api` and `init`) must
/// register because the `graphql-api` handler reads it. `OFF` is the merged
/// default and an invalid value fails parsing instead of being coerced.
#[cfg(test)]
mod metric_citations_serving_control {
    use super::*;
    use clap::ArgMatches;
    use std::env::{remove_var, set_var, var_os};
    use thoth::api::model::metric_citation::MetricCitationsServing;

    const SERVING_ENV: &str = "THOTH_METRIC_CITATIONS_SERVING";

    fn parse(path: &[&str], extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth"];
        argv.extend_from_slice(path);
        argv.extend_from_slice(extra);
        let mut matches = THOTH.clone().try_get_matches_from(argv)?;
        for name in path {
            matches = matches
                .remove_subcommand()
                .filter(|(found, _)| found == name)
                .map(|(_, sub)| sub)
                .expect("sub-matches");
        }
        Ok(matches)
    }

    fn resolve(path: &[&str], extra: &[&str]) -> MetricCitationsServing {
        commands::start::metric_citations_serving(&parse(path, extra).expect("should parse"))
            .expect("setting should resolve")
    }

    #[test]
    fn unset_yields_off_and_on_yields_on_on_both_production_paths() {
        let _lock = super::test_env_lock::hold();
        let previous = var_os(SERVING_ENV);
        remove_var(SERVING_ENV);
        for path in [&["init"][..], &["start", "graphql-api"][..]] {
            assert_eq!(resolve(path, &[]), MetricCitationsServing::Off);
            assert_eq!(
                resolve(path, &["--metric-citations-serving", "OFF"]),
                MetricCitationsServing::Off
            );
            assert_eq!(
                resolve(path, &["--metric-citations-serving", "ON"]),
                MetricCitationsServing::On
            );
            let error = parse(path, &["--metric-citations-serving", "MAYBE"])
                .expect_err("an invalid value must fail parsing");
            assert_eq!(error.kind(), clap::error::ErrorKind::InvalidValue);
        }
        if let Some(previous) = previous {
            set_var(SERVING_ENV, previous);
        }
    }

    #[test]
    fn both_paths_bind_the_documented_variable_and_the_off_default() {
        let _lock = super::test_env_lock::hold();
        let graphql_api = commands::start::COMMAND
            .get_subcommands()
            .find(|command| command.get_name() == "graphql-api")
            .expect("start must declare graphql-api");
        for command in [&*commands::INIT, graphql_api] {
            let argument = command
                .get_arguments()
                .find(|arg| arg.get_id() == "metric-citations-serving")
                .expect("metric-citations-serving must be registered");
            assert_eq!(
                argument.get_env().and_then(|env| env.to_str()),
                Some(SERVING_ENV)
            );
            assert_eq!(argument.get_default_values(), ["OFF"]);
        }
    }

    #[test]
    fn the_typed_parser_accepts_exactly_off_and_on() {
        assert_eq!(
            "OFF".parse::<MetricCitationsServing>(),
            Ok(MetricCitationsServing::Off)
        );
        assert_eq!(
            "ON".parse::<MetricCitationsServing>(),
            Ok(MetricCitationsServing::On)
        );
        for invalid in ["", "off", "on", "true", "1", "OFF "] {
            assert!(invalid.parse::<MetricCitationsServing>().is_err());
        }
        assert_eq!(
            MetricCitationsServing::default(),
            MetricCitationsServing::Off
        );
    }
}

/// Control evidence for the identity settings (`IDENTITY-02`, ADR-0018 section
/// 4.9): both production command paths register the four arguments, every
/// default is off, `WRITE` and invalid values fail startup, and a missing
/// project ID or key resolves to `OFF` instead of failing.
#[cfg(test)]
mod identity_settings_control {
    use super::*;
    use clap::ArgMatches;
    use std::env::{remove_var, var_os};
    use thoth::api::identity::{IdentityMode, PackageRule};

    const ENV: [&str; 4] = [
        "THOTH_IDENTITY_MODE",
        "THOTH_IDENTITY_PROJECT_ID",
        "THOTH_IDENTITY_SERVICE_KEY",
        "THOTH_IDENTITY_PACKAGE_RULE",
    ];

    fn parse(path: &[&str], extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth"];
        argv.extend_from_slice(path);
        argv.extend_from_slice(extra);
        let mut matches = THOTH.clone().try_get_matches_from(argv)?;
        for name in path {
            matches = matches
                .remove_subcommand()
                .filter(|(found, _)| found == name)
                .map(|(_, sub)| sub)
                .expect("sub-matches");
        }
        Ok(matches)
    }

    fn clear_env() -> Vec<(&'static str, Option<std::ffi::OsString>)> {
        let saved = ENV.iter().map(|name| (*name, var_os(name))).collect();
        for name in ENV {
            remove_var(name);
        }
        saved
    }

    fn restore_env(saved: Vec<(&'static str, Option<std::ffi::OsString>)>) {
        for (name, value) in saved {
            if let Some(value) = value {
                std::env::set_var(name, value);
            }
        }
    }

    #[test]
    fn defaults_are_off_on_both_production_paths_and_a_key_without_read_stays_off() {
        let _lock = super::test_env_lock::hold();
        let saved = clear_env();
        for path in [&["init"][..], &["start", "graphql-api"][..]] {
            let runtime = commands::start::identity_runtime(
                &parse(path, &[]).expect("should parse"),
                "https://zitadel.example",
            )
            .expect("defaults resolve");
            assert_eq!(runtime.mode(), IdentityMode::Off);
            assert_eq!(runtime.package_rule(), PackageRule::Off);

            // READ without a project ID and a key is OFF, not a startup failure.
            let runtime = commands::start::identity_runtime(
                &parse(path, &["--identity-mode", "READ"]).expect("should parse"),
                "https://zitadel.example",
            )
            .expect("resolves");
            assert_eq!(runtime.mode(), IdentityMode::Off);

            let runtime = commands::start::identity_runtime(
                &parse(path, &["--identity-package-rule", "ON"]).expect("should parse"),
                "https://zitadel.example",
            )
            .expect("resolves");
            assert_eq!(runtime.package_rule(), PackageRule::On);
        }
        restore_env(saved);
    }

    #[test]
    fn write_and_invalid_values_stop_startup() {
        let _lock = super::test_env_lock::hold();
        let saved = clear_env();
        let path = &["start", "graphql-api"][..];
        for value in ["WRITE", "read", "yes", ""] {
            let matches = parse(path, &["--identity-mode", value]).expect("parses");
            assert!(
                commands::start::identity_runtime(&matches, "https://zitadel.example").is_err(),
                "{value}"
            );
        }
        let error = parse(path, &["--identity-package-rule", "MAYBE"])
            .expect_err("an invalid rule must fail parsing");
        assert_eq!(error.kind(), clap::error::ErrorKind::InvalidValue);
        restore_env(saved);
    }

    #[test]
    fn both_paths_bind_the_documented_variables_and_hide_the_key() {
        let _lock = super::test_env_lock::hold();
        let graphql_api = commands::start::COMMAND
            .get_subcommands()
            .find(|command| command.get_name() == "graphql-api")
            .expect("start must declare graphql-api");
        for command in [&*commands::INIT, graphql_api] {
            for (id, env) in [
                ("identity-mode", ENV[0]),
                ("identity-project-id", ENV[1]),
                ("identity-service-key", ENV[2]),
                ("identity-package-rule", ENV[3]),
            ] {
                let argument = command
                    .get_arguments()
                    .find(|arg| arg.get_id() == id)
                    .unwrap_or_else(|| panic!("{id} must be registered"));
                assert_eq!(argument.get_env().and_then(|e| e.to_str()), Some(env));
            }
            let key = command
                .get_arguments()
                .find(|arg| arg.get_id() == "identity-service-key")
                .unwrap();
            assert!(key.is_hide_env_values_set());
        }
    }
}

/// Control evidence for `THOTH_METRIC_WIDGET_CITATIONS` (`WIDGET-CITATIONS-01`):
/// both production command paths register it, `OFF` is the default and an
/// invalid value fails parsing instead of being coerced.
#[cfg(test)]
mod metric_widget_citations_control {
    use super::*;
    use clap::ArgMatches;
    use std::env::{remove_var, set_var, var_os};
    use thoth::api::model::metric_widget_citations::MetricWidgetCitationsSwitch;

    const SWITCH_ENV: &str = "THOTH_METRIC_WIDGET_CITATIONS";

    fn parse(path: &[&str], extra: &[&str]) -> Result<ArgMatches, clap::Error> {
        let mut argv = vec!["thoth"];
        argv.extend_from_slice(path);
        argv.extend_from_slice(extra);
        let mut matches = THOTH.clone().try_get_matches_from(argv)?;
        for name in path {
            matches = matches
                .remove_subcommand()
                .filter(|(found, _)| found == name)
                .map(|(_, sub)| sub)
                .expect("sub-matches");
        }
        Ok(matches)
    }

    fn resolve(path: &[&str], extra: &[&str]) -> MetricWidgetCitationsSwitch {
        commands::start::metric_widget_citations(&parse(path, extra).expect("should parse"))
            .expect("setting should resolve")
    }

    #[test]
    fn unset_yields_off_and_on_yields_on_on_both_production_paths() {
        let _lock = super::test_env_lock::hold();
        let previous = var_os(SWITCH_ENV);
        remove_var(SWITCH_ENV);
        for path in [&["init"][..], &["start", "graphql-api"][..]] {
            assert_eq!(resolve(path, &[]), MetricWidgetCitationsSwitch::Off);
            assert_eq!(
                resolve(path, &["--metric-widget-citations", "ON"]),
                MetricWidgetCitationsSwitch::On
            );
            let error = parse(path, &["--metric-widget-citations", "MAYBE"])
                .expect_err("an invalid value must fail parsing");
            assert_eq!(error.kind(), clap::error::ErrorKind::InvalidValue);
        }
        if let Some(previous) = previous {
            set_var(SWITCH_ENV, previous);
        }
    }

    #[test]
    fn both_paths_bind_the_documented_variable_and_the_off_default() {
        let _lock = super::test_env_lock::hold();
        let graphql_api = commands::start::COMMAND
            .get_subcommands()
            .find(|command| command.get_name() == "graphql-api")
            .expect("start must declare graphql-api");
        for command in [&*commands::INIT, graphql_api] {
            let argument = command
                .get_arguments()
                .find(|arg| arg.get_id() == "metric-widget-citations")
                .expect("metric-widget-citations must be registered");
            assert_eq!(
                argument.get_env().and_then(|env| env.to_str()),
                Some(SWITCH_ENV)
            );
            assert_eq!(argument.get_default_values(), ["OFF"]);
        }
    }
}
