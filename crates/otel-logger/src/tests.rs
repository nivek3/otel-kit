//! Tests for Logger configuration.

use super::*;
use opentelemetry::KeyValue;
use serial_test::serial;
use tracing::Level;
use tracing_subscriber::fmt::format::FmtSpan;

use super::deserialize::deserialize_span_events;

#[derive(Debug, serde::Deserialize)]
struct TestFmtSpan {
    #[serde(deserialize_with = "deserialize_span_events")]
    span_events: FmtSpan,
}

fn parse_events(input: &str) -> Result<FmtSpan, serde_json::Error> {
    serde_json::from_value::<TestFmtSpan>(serde_json::json!({ "span_events": input }))
        .map(|config| config.span_events)
}

#[test]
fn span_event_prefixes_are_interchangeable() {
    for (name, expected) in [
        ("NEW", FmtSpan::NEW),
        ("ENTER", FmtSpan::ENTER),
        ("EXIT", FmtSpan::EXIT),
        ("CLOSE", FmtSpan::CLOSE),
        ("NONE", FmtSpan::NONE),
        ("ACTIVE", FmtSpan::ACTIVE),
        ("FULL", FmtSpan::FULL),
    ] {
        for prefix in ["FMT::", "FmtSpan::"] {
            assert_eq!(parse_events(&format!("{prefix}{name}")).unwrap(), expected);
        }
    }
    assert_eq!(
        parse_events(" FMT::NEW | FmtSpan::NONE | FmtSpan::CLOSE ").unwrap(),
        FmtSpan::NEW | FmtSpan::CLOSE
    );
}

#[test]
fn span_events_stop_at_full_or_the_first_error() {
    assert_eq!(parse_events("FmtSpan::FULL|BAD").unwrap(), FmtSpan::FULL);
    for input in [
        "NEW",
        "FMT::FMT::NEW",
        "FMT:: NEW",
        "FMT::NEW|",
        "BAD|FMT::FULL",
    ] {
        assert!(parse_events(input).is_err(), "{input}");
    }
    assert_eq!(
        parse_events(" FmtSpan::BAD ").unwrap_err().to_string(),
        "Invalid span events: 'FmtSpan::BAD'. Valid options: FMT::NEW, FMT::ENTER, FMT::EXIT, FMT::CLOSE, FMT::NONE, FMT::ACTIVE, FMT::FULL"
    );
}

#[test]
fn file_retention_defaults_only_when_omitted() {
    for (input, expected) in [
        (r#"{"file_appender":{"enable":true}}"#, 5),
        (r#"{"file_appender":{"enable":true,"max_log_files":0}}"#, 0),
        (r#"{"file_appender":{"enable":true,"max_log_files":1}}"#, 1),
    ] {
        let logger: Logger = serde_json::from_str(input).unwrap();
        let file = logger.file_appender.expect("configured file appender");
        assert!(file.enable);
        assert_eq!(file.max_log_files, expected, "{input}");
    }
}

#[test]
#[serial]
fn test_logger_builder() {
    let logger = Logger::new("test-service")
        .with_level(Level::DEBUG)
        .with_attributes(vec![KeyValue::new("test", "value")]);

    assert_eq!(logger.service_name, "test-service");
    assert_eq!(logger.level, Level::DEBUG);
    assert_eq!(logger.attributes.len(), 1);
}

#[test]
#[serial]
fn test_deserialize_span_events_fmt_format() {
    let result: TestFmtSpan = serde_json::from_str(r#"{"span_events": "FMT::NEW"}"#).unwrap();
    assert_eq!(result.span_events, FmtSpan::NEW);

    let result: TestFmtSpan = serde_json::from_str(r#"{"span_events": "FMT::CLOSE"}"#).unwrap();
    assert_eq!(result.span_events, FmtSpan::CLOSE);

    let result: TestFmtSpan =
        serde_json::from_str(r#"{"span_events": "FMT::NEW|FMT::CLOSE"}"#).unwrap();
    assert_eq!(result.span_events, FmtSpan::NEW | FmtSpan::CLOSE);
}

#[test]
#[serial]
fn test_deserialize_span_events_empty() {
    assert_eq!(parse_events(" \t\n ").unwrap(), FmtSpan::NONE);
    let result: TestFmtSpan = serde_json::from_str(r#"{"span_events": ""}"#).unwrap();
    assert_eq!(result.span_events, FmtSpan::NONE);
}

#[test]
#[serial]
fn test_deserialize_span_events_invalid() {
    let result: Result<TestFmtSpan, _> = serde_json::from_str(r#"{"span_events": "INVALID"}"#);
    assert!(result.is_err());
}

#[test]
#[serial]
fn test_logger_with_file_appender() {
    let file_appender = LoggerFileAppender {
        enable: true,
        non_blocking: false,
        rotation: LogRollingRotation::Daily,
        dir: Some("/var/log/test".to_string()),
        filename_prefix: Some("test".to_string()),
        filename_suffix: Some("log".to_string()),
        max_log_files: 10,
    };

    let logger = Logger::new("test-service").with_file_appender(Some(file_appender));

    assert!(logger.file_appender.is_some());
}

#[test]
#[serial]
fn test_logger_console_control() {
    let logger = Logger::new("test-service");
    assert!(logger.console_enabled);

    let logger = Logger::new("test-service").with_console_enabled(false);
    assert!(!logger.console_enabled);
}

#[cfg(feature = "env")]
fn run_file_env_case(case: &str, vars: &[(&str, &str)]) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::file_env_child", "--nocapture"])
        .env_clear()
        .env("OTEL_KIT_CHILD_CASE", case)
        .envs(vars.iter().copied())
        .output()
        .unwrap();
    // An unmatched --exact filter also exits successfully.
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("file-env-case-ok"),
        "{case} {vars:?}: {output:?}"
    );
}

#[cfg(feature = "env")]
#[test]
fn file_env_child() {
    let Ok(case) = std::env::var("OTEL_KIT_CHILD_CASE") else {
        return;
    };
    if case == "default" {
        let logger = init_logger_from_env(None).unwrap();
        assert_eq!(logger.format, LogFormat::Json);
        assert!(logger.file_appender.unwrap().enable);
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
    println!("file-env-case-ok");
}

#[cfg(feature = "env")]
#[test]
fn test_env_file_appender_parsing() {
    run_file_env_case(
        "default",
        &[("LOG_FILE_ENABLE", "true"), ("LOG_FORMAT", "json")],
    );
}

#[cfg(feature = "env")]
#[test]
fn file_environment_configuration_rejects_invalid_and_removed_settings() {
    const ENABLE: &str = "OTEL_KIT_CONFIG_TEST_FILE_ENABLE";
    run_file_env_case("absent", &[]);
    for value in ["true", "false"] {
        run_file_env_case(value, &[(ENABLE, value)]);
    }
    run_file_env_case("invalid", &[(ENABLE, "invalid")]);
    for (field, value) in [
        ("FORMAT", "json"),
        ("LEVEL", "warn"),
        ("ANSI", "false"),
        ("ROTATION", "invalid"),
        ("MAX_LOG_FILES", "invalid"),
    ] {
        let key = format!("OTEL_KIT_CONFIG_TEST_FILE_{field}");
        run_file_env_case("invalid", &[(ENABLE, "true"), (&key, value)]);
    }
    run_file_env_case("invalid", &[("OTEL_KIT_CONFIG_TEST_FILE_DIR", "./logs")]);
}
