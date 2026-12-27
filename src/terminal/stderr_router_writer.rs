use super::TerminalLogWriter;
use std::fmt;
use std::io;
use std::io::Write;

/// Active writer produced by [`super::StderrRouterMakeWriter`].
pub enum StderrRouterWriter<'a> {
    Direct(Box<dyn Write + 'a>),
    Buffered(TerminalLogWriter),
}

impl fmt::Debug for StderrRouterWriter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct(_) => f.write_str("StderrRouterWriter::Direct(..)"),
            Self::Buffered(writer) => f
                .debug_tuple("StderrRouterWriter::Buffered")
                .field(writer)
                .finish(),
        }
    }
}

impl Write for StderrRouterWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Direct(writer) => writer.write(buf),
            Self::Buffered(writer) => writer.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Direct(writer) => writer.flush(),
            Self::Buffered(writer) => writer.flush(),
        }
    }
}
