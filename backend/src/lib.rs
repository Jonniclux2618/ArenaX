pub mod adapters;
pub mod api_error;
pub mod auth;
pub mod config;
pub mod db;
pub mod http;
pub mod metrics;
pub mod middleware;
pub mod models;
pub mod orchestrator;
pub mod realtime;
pub mod security;
pub mod service;
pub mod telemetry;
pub mod transaction;
pub mod transaction_monitor;
pub mod transaction_test;
pub mod validators;

// Shared OpenAPI contract module: published at the crate root for the
// contract tests (`backend::openapi_spec`) and reused by the docs handler.
pub use crate::http::openapi_spec;
