use crate::{delta::DeltaEncodedIter, info::Info, primitive_block::PrimitiveBlock};
use protobuf_iter::*;

pub struct DenseInfoParser<'a> {
    primitive_block: &'a PrimitiveBlock<'a>,
    versions: PackedIter<'a, PackedVarint, u32>,
    timestamps: DeltaEncodedIter<'a, PackedVarint, i64>,
    changesets: DeltaEncodedIter<'a, PackedVarint, i64>,
    uids: DeltaEncodedIter<'a, PackedVarint, i32>,
    user_sids: DeltaEncodedIter<'a, PackedVarint, i32>,
    visibles: Option<PackedIter<'a, PackedVarint, u32>>,
}

impl<'a> DenseInfoParser<'a> {
    pub fn new(primitive_block: &'a PrimitiveBlock<'a>, data: &'a [u8]) -> Option<Self> {
        let (mut versions, mut timestamps, mut changesets) = (None, None, None);
        let (mut uids, mut user_sids, mut visibles) = (None, None, None);
        for m in MessageIter::new(data) {
            let field = match m.tag {
                1 => &mut versions,
                2 => &mut timestamps,
                3 => &mut changesets,
                4 => &mut uids,
                5 => &mut user_sids,
                6 => &mut visibles,
                _ => continue,
            };
            field.get_or_insert(m.value);
        }

        Some(DenseInfoParser {
            primitive_block,
            versions: versions?.packed_varints(),
            timestamps: DeltaEncodedIter::new(timestamps?),
            changesets: DeltaEncodedIter::new(changesets?),
            uids: DeltaEncodedIter::new(uids?),
            user_sids: DeltaEncodedIter::new(user_sids?),
            visibles: visibles.map(|value| value.packed_varints()),
        })
    }
}

impl<'a> Iterator for DenseInfoParser<'a> {
    type Item = Info<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        Some(Info {
            version: self.versions.next(),
            timestamp: self
                .timestamps
                .next()
                .map(|timestamp| self.primitive_block.convert_date(timestamp as u64)),
            changeset: self.changesets.next().map(|changesets| changesets as u64),
            uid: self.uids.next().map(|uid| uid as u32),
            user: self
                .user_sids
                .next()
                .and_then(|user_sid| self.primitive_block.stringtable.get(user_sid as usize))
                .copied(),
            visible: self
                .visibles
                .as_mut()
                .and_then(|visibles| visibles.next())
                .map(|visible| visible != 0),
        })
    }
}
