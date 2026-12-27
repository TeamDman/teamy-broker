//! Inline Ratatui terminal ownership and bounded log-scrollback capture on `stderr`.

mod inline_terminal;
mod log_buffer;
mod log_entry;
mod log_snapshot;
mod log_writer;
mod stderr_router_make_writer;
mod stderr_router_writer;
mod terminal_logging_handle;
mod text;

pub use inline_terminal::InlineTerminal;
pub use inline_terminal::print_above;
pub use log_buffer::TerminalLogBuffer;
pub use log_entry::TerminalLogEntry;
pub use log_snapshot::TerminalLogSnapshot;
pub use log_writer::TerminalLogWriter;
pub use stderr_router_make_writer::StderrRouterMakeWriter;
pub use stderr_router_writer::StderrRouterWriter;
pub use terminal_logging_handle::TerminalLoggingHandle;
pub use text::escape_terminal_text;
