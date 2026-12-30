//! Tests for Logger configuration.

use opentelemetry::KeyValue;
use rstest::rstest;
use tracing::Level;

use super::{FmtSpan, Logger, LoggerFileAppender};

fn parse_events(input: &str) -> Result<FmtSpan, serde_json::Error> {
    serde_json::from_value::<Logger>(serde_json::json!({ "span_events": input }))
        .map(|config| config.span_events)
}

#[rstest]
#[case::new("NEW", FmtSpan::NEW)]
#[case::enter("ENTER", FmtSpan::ENTER)]
#[case::exit("EXIT", FmtSpan::EXIT)]
#[case::close("CLOSE", FmtSpan::CLOSE)]
#[case::none("NONE", FmtSpan::NONE)]
#[case::active("ACTIVE", FmtSpan::ACTIVE)]
#[case::full("FULL", FmtSpan::FULL)]
fn span_events_accept_both_prefixes(
    #[values("FMT::", "FmtSpan::")] prefix: &str,
    #[case] name: &str,
    #[case] expected: FmtSpan,
) {
    assert_eq!(parse_events(&format!("{prefix}{name}")).unwrap(), expected);
}

#[rstest]
#[case("", FmtSpan::NONE)]
#[case(" \t\n ", FmtSpan::NONE)]
#[case("FMT::NEW|FMT::CLOSE", FmtSpan::NEW | FmtSpan::CLOSE)]
#[case(" FMT::NEW | FmtSpan::NONE | FmtSpan::CLOSE ", FmtSpan::NEW | FmtSpan::CLOSE)]
#[case::full_with_other_events("FMT::NEW|FmtSpan::FULL|FMT::CLOSE", FmtSpan::FULL)]
fn parse_span_events(#[case] input: &str, #[case] expected: FmtSpan) {
    assert_eq!(parse_events(input).unwrap(), expected);
}

#[rstest]
fn reject_invalid_span_events(
    #[values(
        "INVALID",
        "NEW",
        "FMT::FMT::NEW",
        "FMT:: NEW",
        "FMT::NEW|",
        "BAD|FMT::FULL",
        "FMT::FULL|BAD",
        "FmtSpan::FULL|"
    )]
    input: &str,
) {
    assert!(parse_events(input).is_err());
}

#[test]
fn invalid_span_event_lists_valid_options() {
    assert_eq!(
        parse_events(" FmtSpan::BAD ").unwrap_err().to_string(),
        "Invalid span events: 'FmtSpan::BAD'. Valid options: FMT::NEW, FMT::ENTER, FMT::EXIT, FMT::CLOSE, FMT::NONE, FMT::ACTIVE, FMT::FULL"
    );
}

#[rstest]
#[case::default(r#"{"file_appender":{"enable":true}}"#, 0)]
#[case::unlimited(r#"{"file_appender":{"enable":true,"max_log_files":0}}"#, 0)]
#[case::one_file(r#"{"file_appender":{"enable":true,"max_log_files":1}}"#, 1)]
fn file_retention_limit(#[case] input: &str, #[case] expected: usize) {
    let logger: Logger = serde_json::from_str(input).unwrap();
    let file = logger.file_appender.unwrap();
    assert!(file.enable);
    assert_eq!(file.max_log_files, expected);
}

#[test]
fn file_appender_defaults_match_deserialization() {
    let file = LoggerFileAppender::default();
    let parsed: LoggerFileAppender = serde_json::from_str(r#"{"enable":false}"#).unwrap();

    assert_eq!(file.enable, parsed.enable);
    assert_eq!(file.non_blocking, parsed.non_blocking);
    assert_eq!(file.rotation, parsed.rotation);
    assert_eq!(file.dir, parsed.dir);
    assert_eq!(file.filename_prefix, parsed.filename_prefix);
    assert_eq!(file.filename_suffix, parsed.filename_suffix);
    assert_eq!(file.max_log_files, parsed.max_log_files);
    assert_eq!(file.max_log_files, super::default::max_log_files());
}

#[test]
fn logger_builder() {
    let logger = Logger::new("test-service");
    assert!(logger.console_enabled);
    assert!(!logger.otel_logs_enabled);

    let file = LoggerFileAppender {
        enable: true,
        ..Default::default()
    }
    .with_max_log_files(5);
    let logger = logger
        .with_console_enabled(false)
        .with_otel_logs_enabled(true)
        .with_file_appender(Some(file))
        .with_level(Level::DEBUG)
        .with_attributes(vec![KeyValue::new("test", "value")]);

    assert!(!logger.console_enabled);
    assert!(logger.otel_logs_enabled);
    let file = logger.file_appender.as_ref().unwrap();
    assert!(file.enable);
    assert_eq!(file.max_log_files, 5);
    assert_eq!(logger.service_name, "test-service");
    assert_eq!(logger.level, Level::DEBUG);
    assert_eq!(logger.attributes, [KeyValue::new("test", "value")]);

    let logger = logger
        .with_otel_logs_enabled(false)
        .with_file_appender(None);
    assert!(!logger.otel_logs_enabled);
    assert!(logger.file_appender.is_none());
}
