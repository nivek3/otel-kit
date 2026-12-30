#![cfg(feature = "env")]

use otel_logger::{LogFormat, Logger, init_logger_from_env};
use rstest::rstest;

mod common;

fn run_file_env_case(case: &str, vars: &[(&str, &str)]) {
    common::run_child("file_env_child", |cmd| {
        cmd.env("OTEL_KIT_CHILD_CASE", case)
            .envs(vars.iter().copied());
    });
}

#[test]
fn file_env_child() {
    let Ok(case) = std::env::var("OTEL_KIT_CHILD_CASE") else {
        return;
    };
    if case == "default" {
        let logger = init_logger_from_env(None).unwrap();
        assert_eq!(logger.format, LogFormat::Json);
        let file = logger.file_appender.unwrap();
        assert!(file.enable);
        assert_eq!(file.max_log_files, 0);
    } else {
        let result = Logger::from_env(Some("OTEL_KIT_CONFIG_TEST"));
        match case.as_str() {
            "absent" => assert!(result.unwrap().file_appender.is_none()),
            "true" | "false" => assert_eq!(
                result.unwrap().file_appender.unwrap().enable,
                case == "true"
            ),
            "invalid" => {
                let error = result.unwrap_err().to_string();
                assert!(error.contains("OTEL_KIT_CONFIG_TEST_FILE"), "{error}");
            }
            _ => panic!("unknown file configuration case {case}"),
        }
    }
    common::child_done();
}

#[rstest]
#[case::default("default", &[("LOG_FILE_ENABLE", "true"), ("LOG_FORMAT", "json")])]
#[case::absent("absent", &[])]
#[case::enabled("true", &[("OTEL_KIT_CONFIG_TEST_FILE_ENABLE", "true")])]
#[case::disabled("false", &[("OTEL_KIT_CONFIG_TEST_FILE_ENABLE", "false")])]
#[case::invalid_flag("invalid", &[("OTEL_KIT_CONFIG_TEST_FILE_ENABLE", "invalid")])]
#[case::missing_flag("invalid", &[("OTEL_KIT_CONFIG_TEST_FILE_DIR", "./logs")])]
fn file_env(#[case] case: &str, #[case] vars: &[(&str, &str)]) {
    run_file_env_case(case, vars);
}

#[rstest]
#[case::format("FORMAT", "json")]
#[case::level("LEVEL", "warn")]
#[case::ansi("ANSI", "false")]
#[case::rotation("ROTATION", "invalid")]
#[case::max_log_files("MAX_LOG_FILES", "invalid")]
fn rejects_invalid_file_settings(#[case] field: &str, #[case] value: &str) {
    let key = format!("OTEL_KIT_CONFIG_TEST_FILE_{field}");
    run_file_env_case(
        "invalid",
        &[("OTEL_KIT_CONFIG_TEST_FILE_ENABLE", "true"), (&key, value)],
    );
}
