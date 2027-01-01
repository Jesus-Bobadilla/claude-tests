//! FFmpeg error codes said in words a person can act on.
use ffmpeg_the_third::ffi;
use std::{fmt, io, path::Path};

/// Negative code returned by FFmpeg.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AvError(pub i32);

impl AvError {
    fn system(self) -> io::Error {
        io::Error::from_raw_os_error(-self.0)
    }
    pub fn is_eof(self) -> bool {
        self.0 == ffi::AVERROR_EOF
    }
    /// "Give or take something first", not a failure.
    pub fn is_again(self) -> bool {
        self.0 > -200 && self.system().kind() == io::ErrorKind::WouldBlock
    }
}
impl fmt::Display for AvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            ffi::AVERROR_INVALIDDATA => "el contenido no se reconoce o está dañado",
            ffi::AVERROR_DECODER_NOT_FOUND => "falta el decodificador en FFmpeg",
            ffi::AVERROR_ENCODER_NOT_FOUND => "falta el codificador en FFmpeg",
            ffi::AVERROR_DEMUXER_NOT_FOUND | ffi::AVERROR_MUXER_NOT_FOUND => "formato de archivo desconocido",
            ffi::AVERROR_STREAM_NOT_FOUND => "el archivo no tiene imagen ni sonido",
            ffi::AVERROR_PATCHWELCOME => "FFmpeg no admite esta variante del formato",
            ffi::AVERROR_EOF => "el archivo termina antes de tiempo",
            ffi::AVERROR_EXTERNAL => "falló una biblioteca externa de FFmpeg",
            c if c > -200 => {
                let e = self.system();
                return match e.kind() {
                    io::ErrorKind::NotFound => f.write_str("no se encontró el archivo"),
                    io::ErrorKind::PermissionDenied => f.write_str("no hay permiso para abrir el archivo"),
                    io::ErrorKind::IsADirectory => f.write_str("es una carpeta, no un archivo"),
                    io::ErrorKind::StorageFull => f.write_str("no queda espacio en el disco"),
                    io::ErrorKind::OutOfMemory => f.write_str("no hay memoria suficiente"),
                    io::ErrorKind::InvalidInput => f.write_str("FFmpeg no admite estos ajustes"),
                    _ => write!(f, "error del sistema: {e}"),
                };
            }
            c => return write!(f, "error {c} de FFmpeg"),
        })
    }
}
impl std::error::Error for AvError {}

/// File name between quotes, for messages.
pub fn quoted(path: &Path) -> String {
    format!("«{}»", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy())
}
