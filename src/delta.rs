use std::convert::Into;
use std::default::Default;
use std::fmt;
use std::iter::*;

use protobuf_iter::*;

/// An integer that can be delta-encoded. Sums wrap, so that corrupt
/// input cannot overflow.
pub trait Delta: Copy + Default {
    fn wrapping_add(self, other: Self) -> Self;
}

impl Delta for i32 {
    fn wrapping_add(self, other: Self) -> Self {
        i32::wrapping_add(self, other)
    }
}

impl Delta for i64 {
    fn wrapping_add(self, other: Self) -> Self {
        i64::wrapping_add(self, other)
    }
}

#[derive(Clone)]
pub struct DeltaEncodedIter<'a, P: Packed<'a>, T: Delta + From<<P as Packed<'a>>::Item>> {
    inner: PackedIter<'a, P, T>,
    last: T,
}

impl<'a, P: Packed<'a>, T: Delta + From<<P as Packed<'a>>::Item>> DeltaEncodedIter<'a, P, T> {
    pub fn new(value: ParseValue<'a>) -> Self {
        DeltaEncodedIter {
            inner: value.into(),
            last: Default::default(), // 0
        }
    }
}

impl<'a, P: Packed<'a>, T: Delta + From<<P as Packed<'a>>::Item>> Iterator
    for DeltaEncodedIter<'a, P, T>
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|value| {
            self.last = self.last.wrapping_add(value);
            self.last
        })
    }
}

impl<'a, P: Clone + Packed<'a>, T: fmt::Debug + Delta + From<<P as Packed<'a>>::Item>> fmt::Debug
    for DeltaEncodedIter<'a, P, T>
{
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.clone().collect::<Vec<T>>().fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::DeltaEncodedIter;
    use protobuf_iter::{PackedVarint, ParseValue};

    #[test]
    fn test_normal() {
        let mut iter: DeltaEncodedIter<PackedVarint, i64> =
            DeltaEncodedIter::new(ParseValue::LengthDelimited(&[0, 1, 6, 3]));
        assert_eq!(format!("{:?}", iter), "[0, -1, 2, 0]");
        assert_eq!(iter.next(), Some(0));
        assert_eq!(iter.next(), Some(-1));
        assert_eq!(iter.next(), Some(2));
        assert_eq!(iter.next(), Some(0));
        assert_eq!(iter.next(), None);
    }

    #[test]
    fn test_empty() {
        let mut iter: DeltaEncodedIter<PackedVarint, i64> =
            DeltaEncodedIter::new(ParseValue::LengthDelimited(&[]));
        assert_eq!(format!("{:?}", iter), "[]");
        assert_eq!(iter.next(), None);
    }
}
