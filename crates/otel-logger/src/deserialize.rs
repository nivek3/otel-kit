//! Serde deserialization helpers and default values for Logger configuration.

use opentelemetry::KeyValue;
use serde::{Deserialize, de::IntoDeserializer};
use tracing::Level;
use tracing_subscriber::fmt::format::FmtSpan;

use super::config::{LogFormat, LogRollingRotation};

/// Deserialize LogFormat from string
pub fn deserialize_log_format<'de, D>(deserializer: D) -> Result<LogFormat, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?;
    LogFormat::deserialize(s.to_lowercase().trim().into_deserializer())
}

/// Deserialize a required Level field
pub fn deserialize_level_required<'de, D>(deserializer: D) -> Result<Level, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?;
    s.parse().map_err(serde::de::Error::custom)
}

/// Deserialize attributes from string format "key=value,key2=value2"
pub fn deserialize_attributes<'de, D>(deserializer: D) -> Result<Vec<KeyValue>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?;
    if s.is_empty() {
        return Ok(Vec::new());
    }

    s.split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let s = s.trim();
            let (key, value) = s
                .split_once('=')
                .ok_or_else(|| serde::de::Error::custom(format!("Invalid attribute: '{s}'")))?;

            let key = key.trim();
            let value = value.trim();

            if key.is_empty() || value.is_empty() {
                return Err(serde::de::Error::custom(format!(
                    "Empty key or value: '{s}'"
                )));
            }

            Ok(KeyValue::new(key.to_string(), value.to_string()))
        })
        .collect()
}

/// Deserialize span events from string format like "FMT::NEW|FMT::CLOSE"
pub fn deserialize_span_events<'de, D>(deserializer: D) -> Result<FmtSpan, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let input = String::deserialize(deserializer)?;
    let input = input.trim();
    let mut result = FmtSpan::NONE;
    if input.is_empty() {
        return Ok(result);
    }

    for part in input.split('|').map(str::trim) {
        match part {
            "FMT::NEW" | "FmtSpan::NEW" => result |= FmtSpan::NEW,
            "FMT::ENTER" | "FmtSpan::ENTER" => result |= FmtSpan::ENTER,
            "FMT::EXIT" | "FmtSpan::EXIT" => result |= FmtSpan::EXIT,
            "FMT::CLOSE" | "FmtSpan::CLOSE" => result |= FmtSpan::CLOSE,
            "FMT::NONE" | "FmtSpan::NONE" => continue,
            "FMT::ACTIVE" | "FmtSpan::ACTIVE" => result |= FmtSpan::ACTIVE,
            "FMT::FULL" | "FmtSpan::FULL" => result |= FmtSpan::FULL,
            _ => {
                return Err(serde::de::Error::custom(format!(
                    "Invalid span events: '{part}'. Valid options: FMT::NEW, FMT::ENTER, FMT::EXIT, FMT::CLOSE, FMT::NONE, FMT::ACTIVE, FMT::FULL"
                )));
            }
        }
    }

    Ok(result)
}

/// Default values for Logger configuration
pub mod default {
    use super::LogRollingRotation;
    use tracing::Level;
    use tracing_subscriber::fmt::format::FmtSpan;

    /// Returns the default instrumentation scope name, `otel_logger`.
    pub fn service_name() -> String {
        env!("CARGO_CRATE_NAME").to_string()
    }

    /// Returns 0, which leaves the number of retained log files unlimited.
    pub fn max_log_files() -> usize {
        0
    }

    /// Returns the default minimum log level: `INFO`.
    pub fn log_level() -> Level {
        Level::INFO
    }

    /// Returns the default log directory: `./logs`.
    pub fn dir() -> String {
        "./logs".to_string()
    }

    /// Returns the default log filename prefix: `combine`.
    pub fn filename_prefix() -> String {
        "combine".to_string()
    }

    /// Returns the default log filename suffix: `log`.
    pub fn filename_suffix() -> String {
        "log".to_string()
    }

    /// Returns the default span events: creation and closure.
    pub fn span_events() -> FmtSpan {
        FmtSpan::NEW | FmtSpan::CLOSE
    }

    /// Returns the default log file rotation: hourly.
    pub fn rotation() -> LogRollingRotation {
        LogRollingRotation::Hourly
    }

    /// Returns whether console logging is enabled by default: `true`.
    pub fn console_enabled() -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde::de::IntoDeserializer;
    type StrDeserializer<'a> = serde::de::value::StrDeserializer<'a, serde::de::value::Error>;

    #[rstest]
    #[case::compact("compact", LogFormat::Compact)]
    #[case::pretty("pretty", LogFormat::Pretty)]
    #[case::json("json", LogFormat::Json)]
    #[case::padded_uppercase(" COMPACT ", LogFormat::Compact)]
    #[case::mixed_case("Pretty", LogFormat::Pretty)]
    #[case::whitespace("\tJSON\n", LogFormat::Json)]
    fn parse_log_format(#[case] input: &str, #[case] expected: LogFormat) {
        let format = deserialize_log_format::<StrDeserializer>(input.into_deserializer()).unwrap();
        assert_eq!(format, expected);
    }

    #[rstest]
    fn reject_invalid_log_format(#[values("", "invalid")] input: &str) {
        assert!(deserialize_log_format::<StrDeserializer>(input.into_deserializer()).is_err());
    }

    #[test]
    fn test_parse_attributes() {
        assert_eq!(
            deserialize_attributes::<StrDeserializer>("".into_deserializer()).unwrap(),
            vec![]
        );

        let attrs = deserialize_attributes::<StrDeserializer>(
            "key1=value1,key2=value2".into_deserializer(),
        )
        .unwrap();
        assert_eq!(attrs.len(), 2);
    }
}
