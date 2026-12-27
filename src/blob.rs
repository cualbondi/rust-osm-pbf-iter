use std::io;

use libdeflater::{DecompressionError, Decompressor};

/// Largest uncompressed blob, by the PBF specification.
pub const MAX_BLOB_SIZE: usize = 32 * 1024 * 1024;

pub enum Blob {
    Raw(Vec<u8>),
    Zlib {
        data: Vec<u8>,
        /// Size of the uncompressed data, when the file tells it.
        raw_size: Option<u32>,
    },
}

impl Blob {
    /// The uncompressed data. Panics when it cannot be decompressed:
    /// see [`Blob::try_into_data`].
    pub fn into_data(self) -> Vec<u8> {
        self.try_into_data().expect("Bad zlib data")
    }

    /// The uncompressed data, or an error when it cannot be decompressed
    /// or is larger than [`MAX_BLOB_SIZE`].
    pub fn try_into_data(self) -> io::Result<Vec<u8>> {
        let (compressed, raw_size) = match self {
            Blob::Raw(data) => return Ok(data),
            Blob::Zlib { data, raw_size } => (data, raw_size),
        };
        let mut decompressor = Decompressor::new();
        let mut expected_len = match raw_size {
            Some(raw_size) => raw_size as usize,
            None => (4 * compressed.len()).min(MAX_BLOB_SIZE),
        };
        loop {
            if expected_len > MAX_BLOB_SIZE {
                return Err(invalid("blob larger than 32 MiB"));
            }
            let mut decompressed = vec![0; expected_len];
            match decompressor.zlib_decompress(&compressed, &mut decompressed) {
                Ok(len) if raw_size.is_none_or(|raw_size| raw_size as usize == len) => {
                    decompressed.truncate(len);
                    return Ok(decompressed);
                }
                Ok(_) => return Err(invalid("blob smaller than its raw_size")),
                Err(DecompressionError::InsufficientSpace) if raw_size.is_none() => {
                    expected_len = (2 * expected_len).max(1024)
                }
                Err(_) => return Err(invalid("bad zlib data")),
            }
        }
    }
}

pub(crate) fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
