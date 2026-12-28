//! Files that other writers produce and that are corrupt: every one
//! must be read without panicking.

use std::fs;
use std::io::{self, Cursor, ErrorKind};

use osm_pbf_iter::*;

fn varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
    out
}

fn int(tag: u32, value: u64) -> Vec<u8> {
    [varint((tag as u64) << 3), varint(value)].concat()
}

fn bytes(tag: u32, data: &[u8]) -> Vec<u8> {
    [
        varint(((tag as u64) << 3) | 2),
        varint(data.len() as u64),
        data.to_vec(),
    ]
    .concat()
}

fn zigzag(value: i64) -> u64 {
    ((value << 1) ^ (value >> 63)) as u64
}

fn packed(values: &[i64]) -> Vec<u8> {
    values.iter().flat_map(|v| varint(zigzag(*v))).collect()
}

fn stringtable(strings: &[&[u8]]) -> Vec<u8> {
    let table: Vec<u8> = strings.iter().flat_map(|s| bytes(1, s)).collect();
    bytes(1, &table)
}

/// A primitive block with one group of dense nodes.
fn dense_block(strings: &[&[u8]], dense: &[u8], rest: &[u8]) -> Vec<u8> {
    [
        stringtable(strings),
        bytes(2, &bytes(2, dense)),
        rest.to_vec(),
    ]
    .concat()
}

/// Two nodes, 1 and 2, without tags.
fn two_nodes() -> Vec<u8> {
    [
        bytes(1, &packed(&[1, 1])),
        bytes(8, &packed(&[10_000_000, 10_000_000])),
        bytes(9, &packed(&[-10_000_000, 0])),
    ]
    .concat()
}

fn nodes(block: Vec<u8>) -> Vec<Node<'static>> {
    // the nodes borrow the block
    let block = Box::leak(Box::new(PrimitiveBlock::parse(block.leak())));
    block
        .primitives()
        .filter_map(|primitive| match primitive {
            Primitive::Node(node) => Some(node),
            _ => None,
        })
        .collect()
}

fn file(blob_type: &[u8], blob: &[u8]) -> Vec<u8> {
    let header = [bytes(1, blob_type), int(3, blob.len() as u64)].concat();
    [
        (header.len() as u32).to_be_bytes().to_vec(),
        header,
        blob.to_vec(),
    ]
    .concat()
}

fn read(data: Vec<u8>) -> io::Result<Vec<Vec<u8>>> {
    let mut reader = BlobReader::new(Cursor::new(data));
    let mut blobs = Vec::new();
    while let Some(blob) = reader.try_next()? {
        blobs.push(blob.try_into_data()?);
    }
    Ok(blobs)
}

fn error_kind(data: Vec<u8>) -> ErrorKind {
    read(data).expect_err("the file is not valid").kind()
}

#[test]
fn dense_nodes_without_tags_field() {
    let nodes = nodes(dense_block(&[b""], &two_nodes(), &[]));
    assert_eq!(nodes.len(), 2);
    assert_eq!((nodes[0].id, nodes[0].lat, nodes[0].lon), (1, 1.0, -1.0));
    assert_eq!((nodes[1].id, nodes[1].lat, nodes[1].lon), (2, 2.0, -1.0));
    assert!(nodes[0].tags.is_empty());
}

#[test]
fn offsets_are_plain_int64() {
    let degree = 1_000_000_000i64;
    let offsets = [int(19, degree as u64), int(20, -degree as u64)].concat();
    let nodes = nodes(dense_block(&[b""], &two_nodes(), &offsets));
    assert_eq!((nodes[0].lat, nodes[0].lon), (2.0, -2.0));
    assert_eq!((nodes[1].lat, nodes[1].lon), (3.0, -2.0));
}

#[test]
fn huge_offsets_and_granularity_do_not_overflow() {
    let rest = [int(17, u32::MAX as u64), int(19, i64::MIN as u64)].concat();
    let dense = [
        bytes(1, &packed(&[i64::MAX, i64::MAX])),
        bytes(8, &packed(&[i64::MAX, i64::MAX])),
        bytes(9, &packed(&[i64::MIN, i64::MIN])),
    ]
    .concat();
    assert_eq!(nodes(dense_block(&[b""], &dense, &rest)).len(), 2);
}

#[test]
fn strings_that_are_not_utf8_are_empty() {
    let dense = [two_nodes(), bytes(10, &[1, 2, 0, 0])].concat();
    let nodes = nodes(dense_block(&[b"", b"name", b"\xff\xfe"], &dense, &[]));
    assert_eq!(nodes[0].tags, [("name", "")]);
}

#[test]
fn tags_out_of_the_stringtable_are_dropped() {
    let dense = [two_nodes(), bytes(10, &[1, 9, 1, 1, 0, 7, 7, 0])].concat();
    let nodes = nodes(dense_block(&[b"", b"k"], &dense, &[]));
    assert_eq!(nodes[0].tags, [("k", "k")]);
    assert!(nodes[1].tags.is_empty());
}

#[test]
fn user_out_of_the_stringtable_is_none() {
    let info = [
        bytes(1, &[1, 1]),
        bytes(2, &packed(&[1, 1])),
        bytes(3, &packed(&[1, 1])),
        bytes(4, &packed(&[1, 1])),
        bytes(5, &packed(&[9, 0])),
    ]
    .concat();
    let dense = [two_nodes(), bytes(5, &info)].concat();
    let nodes = nodes(dense_block(&[b""], &dense, &[]));
    assert_eq!(nodes[0].info.as_ref().unwrap().user, None);
}

#[test]
fn dense_nodes_without_info() {
    let block = fs::read("tests/data/tag_lengths.osm.pbf").unwrap();
    for blob in read(block).unwrap() {
        let block = PrimitiveBlock::parse(&blob);
        for group in protobuf_iter::MessageIter::new(&blob).tag::<&[u8]>(2) {
            for dense in protobuf_iter::MessageIter::new(group).tag::<&[u8]>(2) {
                let with_info: Vec<_> = DenseNodesParser::new(&block, dense).collect();
                let without: Vec<_> = DenseNodesParser::without_info(&block, dense).collect();
                assert!(!with_info.is_empty());
                assert_eq!(with_info.len(), without.len());
                for (a, b) in with_info.iter().zip(&without) {
                    assert_eq!((a.id, a.lat, a.lon, &a.tags), (b.id, b.lat, b.lon, &b.tags));
                    assert!(b.info.is_none());
                }
            }
        }
    }
}

#[test]
fn empty_file_has_no_blobs() {
    assert!(read(Vec::new()).unwrap().is_empty());
}

#[test]
fn raw_blob() {
    let blobs = read(file(b"OSMData", &bytes(1, b"abc"))).unwrap();
    assert_eq!(blobs, [b"abc"]);
}

#[test]
fn other_blob_types_are_skipped() {
    let data = [
        file(b"OSMHeader", &bytes(1, b"header")),
        file(b"OSMData", &bytes(1, b"abc")),
    ]
    .concat();
    assert_eq!(read(data).unwrap(), [b"abc"]);
}

#[test]
fn truncated_file_is_an_error() {
    let data = file(b"OSMData", &bytes(1, b"abc"));
    for len in 1..data.len() {
        assert_eq!(
            error_kind(data[..len].to_vec()),
            ErrorKind::UnexpectedEof,
            "cut at {len}"
        );
    }
    // the infallible iterator ends instead
    assert_eq!(BlobReader::new(Cursor::new(&data[..5])).count(), 0);
}

#[test]
fn file_that_is_not_pbf_is_an_error() {
    assert_eq!(
        error_kind(b"<?xml version='1.0'?><osm/>".to_vec()),
        ErrorKind::InvalidData
    );
    assert_eq!(error_kind(vec![0, 0, 0, 0]), ErrorKind::InvalidData);
}

#[test]
fn oversized_lengths_are_errors() {
    assert_eq!(
        error_kind(vec![0x7f, 0xff, 0xff, 0xff]),
        ErrorKind::InvalidData
    );
    let header = [bytes(1, b"OSMData"), int(3, u32::MAX as u64)].concat();
    let data = [(header.len() as u32).to_be_bytes().to_vec(), header].concat();
    assert_eq!(error_kind(data), ErrorKind::InvalidData);
}

#[test]
fn compression_other_than_zlib_is_an_error() {
    for tag in 4..=7 {
        let blob = [int(2, 3), bytes(tag, b"abc")].concat();
        assert_eq!(error_kind(file(b"OSMData", &blob)), ErrorKind::Unsupported);
    }
    assert_eq!(
        error_kind(file(b"OSMData", &int(2, 3))),
        ErrorKind::InvalidData
    );
}

#[test]
fn bad_zlib_data_is_an_error() {
    let original = fs::read("tests/data/tag_lengths.osm.pbf").unwrap();
    let good = read(original.clone()).unwrap();

    let mut corrupt = original.clone();
    let last = corrupt.len() - 20;
    corrupt[last] ^= 0xff;
    assert_eq!(error_kind(corrupt), ErrorKind::InvalidData);

    // a wrong raw_size, and none at all
    let mut reader = BlobReader::new(Cursor::new(original));
    while let Some(blob) = reader.try_next().unwrap() {
        let Blob::Zlib { data, raw_size } = blob else {
            panic!("the fixture is compressed");
        };
        let raw_size = raw_size.unwrap();
        for wrong in [0, raw_size - 1, raw_size + 1] {
            let blob = Blob::Zlib {
                data: data.clone(),
                raw_size: Some(wrong),
            };
            assert!(blob.try_into_data().is_err());
        }
        let blob = Blob::Zlib {
            data,
            raw_size: None,
        };
        assert!(good.contains(&blob.try_into_data().unwrap()));
    }
}

/// Reads everything of a block, as a caller would.
fn read_all(data: &[u8]) -> usize {
    let block = PrimitiveBlock::parse(data);
    let mut read = 0;
    for primitive in block.primitives() {
        read += 1 + match primitive {
            Primitive::Node(node) => node.tags.len(),
            Primitive::Way(way) => way.tags().count() + way.refs().count(),
            Primitive::Relation(relation) => relation.tags().count() + relation.members().count(),
        };
    }
    read
}

#[test]
fn corrupt_blocks_do_not_panic() {
    for name in [
        "64bit_ids",
        "multipolygon",
        "tag_lengths",
        "two_primitive_groups",
    ] {
        let data = fs::read(format!("tests/data/{name}.osm.pbf")).unwrap();
        for block in read(data).unwrap() {
            assert!(read_all(&block) > 0);
            let mut corrupt = block.clone();
            // every bit of a small block, and a sample of a large one
            let bits = 8 * block.len();
            for bit in (0..bits).step_by((bits / 20_000) | 1) {
                corrupt[bit / 8] ^= 1 << (bit % 8);
                read_all(&corrupt);
                corrupt[bit / 8] = block[bit / 8];
            }
            for len in (0..block.len()).step_by((block.len() / 2_000) | 1) {
                read_all(&block[..len]);
            }
        }
    }
}
