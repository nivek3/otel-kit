# Changelog

## [Unreleased]

### Added

- Add `signal()` for Axum graceful shutdown on Ctrl+C and Unix SIGTERM.
- Demonstrate draining queued writes before closing SQLite, optional Redis and logging.
- Demonstrate stopping HTTP redirects and HTTPS requests with one signal.
