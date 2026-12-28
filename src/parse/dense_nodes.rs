use crate::{Node, PrimitiveBlock, delta::DeltaEncodedIter, dense_info::DenseInfoParser};
use protobuf_iter::*;

pub struct DenseNodesParser<'a> {
    primitive_block: &'a PrimitiveBlock<'a>,
    ids: DeltaEncodedIter<'a, PackedVarint, i64>,
    lats: DeltaEncodedIter<'a, PackedVarint, i64>,
    lons: DeltaEncodedIter<'a, PackedVarint, i64>,
    infos: Option<DenseInfoParser<'a>>,
    /// Indexes in the stringtable of the key and the value of each tag,
    /// with a 0 after the tags of each node. Empty when no node has tags.
    keys_vals: PackedIter<'a, PackedVarint, u32>,
}

impl<'a> DenseNodesParser<'a> {
    pub fn new(primitive_block: &'a PrimitiveBlock<'a>, data: &'a [u8]) -> Self {
        Self::parse(primitive_block, data, true)
    }

    /// Like [`DenseNodesParser::new`], but the nodes have no `info`:
    /// skipping it is faster for callers that do not read it.
    pub fn without_info(primitive_block: &'a PrimitiveBlock<'a>, data: &'a [u8]) -> Self {
        Self::parse(primitive_block, data, false)
    }

    fn parse(primitive_block: &'a PrimitiveBlock<'a>, data: &'a [u8], with_info: bool) -> Self {
        let mut parser = DenseNodesParser {
            primitive_block,
            ids: DeltaEncodedIter::new(ParseValue::LengthDelimited(&[])),
            lats: DeltaEncodedIter::new(ParseValue::LengthDelimited(&[])),
            lons: DeltaEncodedIter::new(ParseValue::LengthDelimited(&[])),
            infos: None,
            keys_vals: PackedIter::new(&[]),
        };
        for m in MessageIter::new(data) {
            match m.tag {
                1 => parser.ids = DeltaEncodedIter::new(m.value),
                5 if with_info => parser.infos = DenseInfoParser::new(primitive_block, *m.value),
                8 => parser.lats = DeltaEncodedIter::new(m.value),
                9 => parser.lons = DeltaEncodedIter::new(m.value),
                10 => parser.keys_vals = PackedIter::new(*m.value),
                _ => (),
            }
        }
        parser
    }
}

impl<'a> Iterator for DenseNodesParser<'a> {
    type Item = Node<'a>;

    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        let id = self.ids.next()? as u64;
        let lat = self.primitive_block.convert_lat(self.lats.next()?);
        let lon = self.primitive_block.convert_lon(self.lons.next()?);

        let stringtable = &self.primitive_block.stringtable;
        let mut tags = Vec::new();
        while let Some(k) = self.keys_vals.next().filter(|k| *k != 0) {
            let v = self.keys_vals.next().unwrap_or(0);
            // a tag that points out of the stringtable is dropped
            if let (Some(key), Some(val)) =
                (stringtable.get(k as usize), stringtable.get(v as usize))
            {
                tags.push((*key, *val));
            }
        }

        let info = self.infos.as_mut().and_then(|infos| infos.next());

        Some(Node {
            id,
            lat,
            lon,
            info,
            tags,
        })
    }
}
