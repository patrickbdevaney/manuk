//! manuk-mcp: the agent browser as an MCP server. `session` holds the tool logic against a
//! [`backend::Backend`]; `server` is the stdio JSON-RPC adapter.

pub mod backend;
pub mod isolated;
pub mod cdp;
pub mod downloads;
pub use manuk_agent::confine;
pub mod hub;
pub mod isolation;
pub mod overlay;
pub mod policy;
pub mod server;
pub mod session;
pub mod taint;
#[cfg(unix)]
pub mod zygote;

pub use backend::Backend;
pub use session::{Output, Session};
