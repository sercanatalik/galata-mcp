//! galata-mcp: an MCP server over galata-markets.
//!
//! An assistant reads markets, the book, risk, signals and the watcher's
//! messages through it, and proposes orders. **A real order is never sent by
//! a tool call**: it is held until a person holding the `trade` grant
//! approves the exact order, in the calling session or on a confirm page.
//!
//! The service holds the one token galata-markets knows it by; a caller
//! holds no galata secret. See `docs/` for configuration, tools and orders.

pub mod admit;
pub mod app;
pub mod bridge;
pub mod config;
pub mod orders;
pub mod record;
pub mod server;
pub mod tools;
pub mod upstream;
