use std::marker::PhantomData;

use serde::Serialize;

use crate::database::AsStr;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct DatabaseKey<'a> {
    pub e:           &'a str,
    pub stored_type: &'a str,
    #[serde(skip)]
    pub _p:          PhantomData<&'a u8>
}

impl PartialEq for DatabaseKey<'_> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.e == other.e && self.stored_type == other.stored_type
    }
}

impl Eq for DatabaseKey<'_> {}

impl PartialOrd for DatabaseKey<'_> {
    #[inline(always)]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DatabaseKey<'_> {
    #[inline(always)]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.e
            .cmp(other.e)
            .then_with(|| self.stored_type.cmp(other.stored_type))
    }
}

impl AsStr for DatabaseKey<'_> {
    #[inline]
    fn as_str(&self) -> impl AsRef<str> {
        let mut s = String::with_capacity(self.e.len() + 1 + self.stored_type.len());
        s.push_str(self.e);
        s.push(':');
        s.push_str(self.stored_type);
        s
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct StoredType<'a> {
    pub entry: &'a str,
    pub one:   u128,
    pub data:  &'a [RandomNestedStructure<'a>]
}

impl PartialEq for StoredType<'_> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.one == other.one
            && self.data.len() == other.data.len()
            && (std::ptr::eq(self.data.as_ptr(), other.data.as_ptr()) || self.data == other.data)
            && (std::ptr::eq(self.entry.as_ptr(), other.entry.as_ptr()) || self.entry == other.entry)
    }
}

impl Eq for StoredType<'_> {}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct RandomNestedStructure<'a> {
    pub val:   &'a str,
    pub score: u64,
    #[serde(skip)]
    pub _p:    PhantomData<&'a u8>
}

impl PartialEq for RandomNestedStructure<'_> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.score == other.score && self.val == other.val
    }
}

impl Eq for RandomNestedStructure<'_> {}
