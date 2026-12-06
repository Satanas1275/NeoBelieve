#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("YouTube : {0}")]
    Yt(String),
    #[error("réseau : {0}")]
    Net(String),
    #[error("fichier : {0}")]
    Io(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<rustypipe::error::Error> for Error {
    fn from(e: rustypipe::error::Error) -> Self { Error::Yt(e.to_string()) }
}
impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self { Error::Net(e.to_string()) }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self { Error::Io(e.to_string()) }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self { Error::Io(e.to_string()) }
}
