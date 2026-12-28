use std::io::{self, ErrorKind, Read};

use crate::blob::{Blob, MAX_BLOB_SIZE, invalid};
use protobuf_iter::*;

/// Largest blob header, by the PBF specification.
const MAX_HEADER_SIZE: usize = 64 * 1024;

pub struct BlobReader<R> {
    read: R,
}

impl<R: Read> BlobReader<R> {
    pub fn new(r: R) -> Self {
        BlobReader { read: r }
    }

    pub fn into_inner(self) -> R {
        self.read
    }

    pub fn get_mut(&mut self) -> &mut R {
        &mut self.read
    }

    /// The next `OSMData` blob, or `None` at the end of the file and
    /// when the file cannot be read: see [`BlobReader::try_read_blob`].
    pub fn read_blob(read: &mut R) -> Option<Blob> {
        Self::try_read_blob(read).ok().flatten()
    }

    /// The next `OSMData` blob, or `None` at the end of the file. Blobs
    /// of other types are skipped. A file that ends in the middle of a
    /// blob, a blob that is not a PBF blob or is larger than the
    /// specification allows, and a compression other than zlib are
    /// errors.
    pub fn try_read_blob(read: &mut R) -> io::Result<Option<Blob>> {
        loop {
            let mut len_buf = [0; 4];
            let mut filled = 0;
            while filled < len_buf.len() {
                match read.read(&mut len_buf[filled..]) {
                    Ok(0) if filled == 0 => return Ok(None),
                    Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            let len = u32::from_be_bytes(len_buf) as usize;
            if len > MAX_HEADER_SIZE {
                return Err(invalid("blob header larger than 64 KiB"));
            }
            let header_buf = Self::read_exact(read, len)?;
            let blob_header = parse_blob_header(&header_buf)?;
            if blob_header.datasize > MAX_BLOB_SIZE {
                return Err(invalid("blob larger than 32 MiB"));
            }
            let blob_buf = Self::read_exact(read, blob_header.datasize)?;
            if blob_header.is_osm_data {
                return parse_blob(&blob_buf).map(Some);
            }
        }
    }

    /// Like `Iterator::next`, but tells an error from the end of the
    /// file: see [`BlobReader::try_read_blob`].
    pub fn try_next(&mut self) -> io::Result<Option<Blob>> {
        Self::try_read_blob(&mut self.read)
    }

    fn read_exact(reader: &mut R, len: usize) -> io::Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(len);
        reader.take(len as u64).read_to_end(&mut buf)?;
        if buf.len() < len {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        Ok(buf)
    }
}

/// Ends at the first blob that cannot be read, like at the end of the
/// file: use [`BlobReader::try_next`] to tell them apart.
impl<R: Read> Iterator for BlobReader<R> {
    type Item = Blob;

    fn next(&mut self) -> Option<Self::Item> {
        Self::read_blob(&mut self.read)
    }
}

struct BlobHeader {
    is_osm_data: bool,
    datasize: usize,
}

fn parse_blob_header(data: &[u8]) -> io::Result<BlobHeader> {
    let mut is_osm_data = None;
    let mut datasize = None;
    for m in MessageIter::new(data) {
        match m.tag {
            // type
            1 => is_osm_data = Some(m.value.get_data() == b"OSMData"),
            // datasize
            3 => datasize = Some(Into::<u32>::into(m.value) as usize),
            _ => (),
        }
    }
    match (is_osm_data, datasize) {
        (Some(is_osm_data), Some(datasize)) => Ok(BlobHeader {
            is_osm_data,
            datasize,
        }),
        _ => Err(invalid("not a PBF blob header")),
    }
}

fn parse_blob(data: &[u8]) -> io::Result<Blob> {
    let mut raw_size = None;
    let mut zlib = None;
    for m in MessageIter::new(data) {
        match m.tag {
            1 => return Ok(Blob::Raw(Vec::from(m.value.get_data()))),
            2 => raw_size = Some(m.value.into()),
            3 => zlib = Some(Vec::from(m.value.get_data())),
            // lzma, bzip2, lz4, zstd
            4..=7 => {
                return Err(io::Error::new(
                    ErrorKind::Unsupported,
                    "blob compressed with something other than zlib",
                ));
            }
            _ => (),
        }
    }
    match zlib {
        Some(data) => Ok(Blob::Zlib { data, raw_size }),
        None => Err(invalid("blob without data")),
    }
}
