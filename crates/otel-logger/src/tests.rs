//! Tests for Logger configuration.

use opentelemetry::KeyValue;
use rstest::rstest;
use tracing::Level;

use super::{FmtSpan, Logger};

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
#[case::default(r#"{"file_appender":{"enable":true}}"#, 5)]
#[case::unlimited(r#"{"file_appender":{"enable":true,"max_log_files":0}}"#, 0)]
#[case::one_file(r#"{"file_appender":{"enable":true,"max_log_files":1}}"#, 1)]
fn file_retention_defaults_only_when_omitted(#[case] input: &str, #[case] expected: usize) {
    let logger: Logger = serde_json::from_str(input).unwrap();
    let file = logger.file_appender.unwrap();
    assert!(file.enable);
    assert_eq!(file.max_log_files, expected);
}

#[test]
fn logger_builder() {
    let logger = Logger::new("test-service");
    assert!(logger.console_enabled);

    let logger = logger
        .with_console_enabled(false)
        .with_level(Level::DEBUG)
        .with_attributes(vec![KeyValue::new("test", "value")]);

    assert!(!logger.console_enabled);
    assert_eq!(logger.service_name, "test-service");
    assert_eq!(logger.level, Level::DEBUG);
    assert_eq!(logger.attributes, [KeyValue::new("test", "value")]);
}
