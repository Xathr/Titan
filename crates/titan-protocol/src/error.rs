use std::io;

pub type Result<T, E = ProtocolError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
    #[error("unexpected end of packet data")]
    UnexpectedEof,
    #[error("VarInt is longer than 5 bytes")]
    VarIntTooLong,
    #[error("packet length {0} is invalid")]
    InvalidPacketLength(i32),
    #[error("packet of {len} bytes exceeds the maximum of {max}")]
    PacketTooLarge { len: usize, max: usize },
    #[error("string is too long ({len} > {max})")]
    StringTooLong { len: usize, max: usize },
    #[error("string is not valid UTF-8")]
    InvalidUtf8,
    #[error("negative length {0}")]
    NegativeLength(i32),
    #[error("{0} unread bytes left after decoding packet")]
    TrailingBytes(usize),
    #[error("invalid value {value} for {what}")]
    InvalidValue { what: &'static str, value: i32 },
}

impl ProtocolError {
    /// True when the error just means the peer closed the connection.
    pub fn is_disconnect(&self) -> bool {
        matches!(self, Self::Io(e) if matches!(
            e.kind(),
            io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::BrokenPipe
        ))
    }
}
