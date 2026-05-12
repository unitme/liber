use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapacityKind {
    FixedStr,
    FixedVec,
    Scratch,
    Url,
    Formats,
    Signature,
    PlayerTransforms,
    Ring,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseError {
    ExpectedObject,
    ExpectedArray,
    ExpectedString,
    ExpectedNumber,
    MissingField,
    UnclosedJson,
    InvalidEscape,
    InvalidUtf8,
    InvalidPercentEncoding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransportError {
    Pending,
    Eof,
    Fault,
    Capacity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidId,
    Capacity(CapacityKind),
    Parse(ParseError),
    Transport(TransportError),
    NoAudioFormat,
    UnsupportedPlayer,
    InvalidState,
}

impl From<ParseError> for Error {
    #[inline]
    fn from(value: ParseError) -> Self {
        Self::Parse(value)
    }
}

impl From<TransportError> for Error {
    #[inline]
    fn from(value: TransportError) -> Self {
        Self::Transport(value)
    }
}

impl fmt::Display for CapacityKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::FixedStr => "fixed string capacity exceeded",
            Self::FixedVec => "fixed vector capacity exceeded",
            Self::Scratch => "scratch buffer capacity exceeded",
            Self::Url => "url buffer capacity exceeded",
            Self::Formats => "format capacity exceeded",
            Self::Signature => "signature capacity exceeded",
            Self::PlayerTransforms => "player transform capacity exceeded",
            Self::Ring => "ring capacity is invalid",
        })
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ExpectedObject => "expected json object",
            Self::ExpectedArray => "expected json array",
            Self::ExpectedString => "expected json string",
            Self::ExpectedNumber => "expected json number",
            Self::MissingField => "missing field",
            Self::UnclosedJson => "unclosed json value",
            Self::InvalidEscape => "invalid json escape",
            Self::InvalidUtf8 => "invalid utf-8",
            Self::InvalidPercentEncoding => "invalid percent encoding",
        })
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pending => "transport pending",
            Self::Eof => "transport reached eof",
            Self::Fault => "transport fault",
            Self::Capacity => "transport destination capacity exceeded",
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId => f.write_str("invalid YouTube id"),
            Self::Capacity(kind) => kind.fmt(f),
            Self::Parse(err) => err.fmt(f),
            Self::Transport(err) => err.fmt(f),
            Self::NoAudioFormat => f.write_str("no supported audio format"),
            Self::UnsupportedPlayer => f.write_str("unsupported YouTube player challenge"),
            Self::InvalidState => f.write_str("invalid stream state"),
        }
    }
}

impl std::error::Error for Error {}
