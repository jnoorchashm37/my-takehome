use std::{io::Write, path::PathBuf};

use crate::{
    database::{Db, DbReader, DbWriter},
    types::{DatabaseKey, RandomNestedStructure, StoredType}
};

const MAGIC: u32 = 0x04_02_01_DB;
const WYMIX_HASH_XOR: u64 = 0xe7037ed1a0b428db;

const EMPTY: u64 = 0;
const TOMBSTONE: u64 = 1;
const SLOT_BYTES: usize = 12;

#[inline(always)]
fn wymix(a: u64, b: u64) -> u64 {
    let r = (a as u128).wrapping_mul(b as u128);
    (r as u64) ^ ((r >> 64) as u64)
}

#[inline(always)]
fn wyhash_bytes(data: &[u8], seed: u64) -> u64 {
    let len = data.len();
    let p = data.as_ptr();
    let s = seed ^ 0xa0761d6478bd642f;
    unsafe {
        if len <= 8 {
            if len >= 4 {
                let a = u32::from_le_bytes(std::ptr::read_unaligned(p as *const [u8; 4])) as u64;
                let b =
                    u32::from_le_bytes(std::ptr::read_unaligned(p.add(len - 4) as *const [u8; 4]))
                        as u64;
                return wymix(a ^ WYMIX_HASH_XOR, b ^ s) ^ (len as u64);
            }
            if len > 0 {
                let a = (*p as u64) << 16 | (*p.add(len >> 1) as u64) << 8 | *p.add(len - 1) as u64;
                return wymix(a ^ WYMIX_HASH_XOR, s) ^ (len as u64);
            }
            return wymix(WYMIX_HASH_XOR, s);
        }
        if len <= 16 {
            let a = u64::from_le_bytes(std::ptr::read_unaligned(p as *const [u8; 8]));
            let b = u64::from_le_bytes(std::ptr::read_unaligned(p.add(len - 8) as *const [u8; 8]));
            return wymix(a ^ WYMIX_HASH_XOR, b ^ s) ^ (len as u64);
        }
        if len <= 32 {
            let a = u64::from_le_bytes(std::ptr::read_unaligned(p as *const [u8; 8]))
                ^ u64::from_le_bytes(std::ptr::read_unaligned(p.add(8) as *const [u8; 8]));
            let b = u64::from_le_bytes(std::ptr::read_unaligned(p.add(len - 16) as *const [u8; 8]))
                ^ u64::from_le_bytes(std::ptr::read_unaligned(p.add(len - 8) as *const [u8; 8]));
            return wymix(a ^ WYMIX_HASH_XOR, b ^ s) ^ (len as u64);
        }
        let mut s = s;
        let mut i = 0usize;
        while i + 16 <= len {
            s = wymix(
                u64::from_le_bytes(std::ptr::read_unaligned(p.add(i) as *const [u8; 8]))
                    ^ WYMIX_HASH_XOR,
                u64::from_le_bytes(std::ptr::read_unaligned(p.add(i + 8) as *const [u8; 8])) ^ s
            );
            i += 16;
        }
        wymix(
            u64::from_le_bytes(std::ptr::read_unaligned(p.add(len - 16) as *const [u8; 8]))
                ^ WYMIX_HASH_XOR,
            u64::from_le_bytes(std::ptr::read_unaligned(p.add(len - 8) as *const [u8; 8])) ^ s
        ) ^ (len as u64)
    }
}

#[inline(always)]
fn hash_key(e: &str, st: &str) -> u64 {
    let h1 = wyhash_bytes(e.as_bytes(), 0x517cc1b727220a95);
    let h = wyhash_bytes(st.as_bytes(), h1);
    h | 2
}

struct Slot {
    hash:  u64,
    key:   (&'static str, &'static str),
    value: StoredType<'static>
}

struct FastMap {
    slots: Vec<Slot>,
    mask:  usize,
    count: usize
}

impl FastMap {
    fn with_capacity(n: usize) -> Self {
        let size = (n * 2).next_power_of_two().max(16);
        Self::with_size(size)
    }

    fn with_size(size: usize) -> Self {
        let mut slots = Vec::with_capacity(size);
        for _ in 0..size {
            slots.push(Slot {
                hash:  EMPTY,
                key:   ("", ""),
                value: StoredType { entry: "", one: 0, data: &[] }
            });
        }
        FastMap { slots, mask: size - 1, count: 0 }
    }

    fn grow(&mut self) {
        let new_size = self.slots.len() * 2;
        let mut new_map = FastMap::with_size(new_size);
        for slot in &self.slots {
            if slot.hash >= 2 {
                new_map.insert_with_hash(slot.hash, slot.key, slot.value);
            }
        }
        *self = new_map;
    }

    #[inline(always)]
    fn insert_with_hash(
        &mut self,
        h: u64,
        key: (&'static str, &'static str),
        value: StoredType<'static>
    ) {
        let mut idx = h as usize & self.mask;
        loop {
            let slot_hash = unsafe { self.slots.get_unchecked(idx) }.hash;
            if slot_hash < 2 {
                let slot = unsafe { self.slots.get_unchecked_mut(idx) };
                slot.hash = h;
                slot.key = key;
                slot.value = value;
                self.count += 1;
                return;
            }
            if slot_hash == h && unsafe { self.slots.get_unchecked(idx) }.key == key {
                unsafe { self.slots.get_unchecked_mut(idx) }.value = value;
                return;
            }
            idx = (idx + 1) & self.mask;
        }
    }

    #[inline(always)]
    fn insert(&mut self, key: (&'static str, &'static str), value: StoredType<'static>) {
        if self.count * 4 >= self.slots.len() * 3 {
            self.grow();
        }
        let h = hash_key(key.0, key.1);
        self.insert_with_hash(h, key, value);
    }

    #[inline(always)]
    fn get(&self, e: &str, st: &str) -> Option<StoredType<'static>> {
        let h = hash_key(e, st);
        let mut idx = h as usize & self.mask;
        loop {
            let slot = unsafe { self.slots.get_unchecked(idx) };
            if slot.hash == EMPTY {
                return None;
            }
            if slot.hash == h && slot.key.0 == e && slot.key.1 == st {
                return Some(slot.value);
            }
            idx = (idx + 1) & self.mask;
        }
    }

    #[inline(always)]
    fn remove(&mut self, e: &str, st: &str) -> Option<StoredType<'static>> {
        let h = hash_key(e, st);
        let mut idx = h as usize & self.mask;
        loop {
            let slot = unsafe { self.slots.get_unchecked(idx) };
            if slot.hash == EMPTY {
                return None;
            }
            if slot.hash == h && slot.key.0 == e && slot.key.1 == st {
                let value = slot.value;
                unsafe { self.slots.get_unchecked_mut(idx) }.hash = TOMBSTONE;
                self.count -= 1;
                return Some(value);
            }
            idx = (idx + 1) & self.mask;
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&(&'static str, &'static str), &StoredType<'static>)> {
        self.slots
            .iter()
            .filter(|s| s.hash >= 2)
            .map(|s| (&s.key, &s.value))
    }
}

const ENTRY_SIZE: usize = 64;

struct ReadOnly {
    buf:         Vec<u8>,
    table_start: usize,
    data_start:  usize,
    table_mask:  usize,
    count:       usize
}

impl ReadOnly {
    fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() < 16 {
            return None;
        }
        let base = bytes.as_ptr();
        unsafe {
            let magic = u32::from_le_bytes(std::ptr::read_unaligned(base as *const [u8; 4]));
            if magic != MAGIC {
                return None;
            }
            let count = u32::from_le_bytes(std::ptr::read_unaligned(base.add(4) as *const [u8; 4]))
                as usize;
            let table_bits =
                u32::from_le_bytes(std::ptr::read_unaligned(base.add(8) as *const [u8; 4]))
                    as usize;

            if table_bits > 30 {
                return None;
            }

            let table_size = 1usize << table_bits;
            let table_mask = table_size - 1;
            let table_start = 16;
            let data_start = 16 + table_size * SLOT_BYTES;

            if bytes.len() < data_start + count * ENTRY_SIZE {
                return None;
            }

            Some(ReadOnly { buf: bytes, table_start, data_start, table_mask, count })
        }
    }

    #[inline(always)]
    fn read(&self, e: &str, st: &str) -> Option<StoredType<'static>> {
        let h = hash_key(e, st);
        let mut idx = h as usize & self.table_mask;
        let base = self.buf.as_ptr();

        loop {
            unsafe {
                let slot_off = self.table_start + idx * SLOT_BYTES;
                let slot_hash = u64::from_le_bytes(std::ptr::read_unaligned(
                    base.add(slot_off) as *const [u8; 8]
                ));

                if slot_hash == EMPTY {
                    return None;
                }

                if slot_hash == h {
                    let data_off = u32::from_le_bytes(std::ptr::read_unaligned(
                        base.add(slot_off + 8) as *const [u8; 4]
                    )) as usize;

                    let p = base.add(self.data_start + data_off);

                    let e_ptr = u64::from_le_bytes(std::ptr::read_unaligned(p as *const [u8; 8]))
                        as *const u8;
                    let e_len =
                        u32::from_le_bytes(std::ptr::read_unaligned(p.add(8) as *const [u8; 4]))
                            as usize;
                    let file_e =
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(e_ptr, e_len));

                    let st_ptr =
                        u64::from_le_bytes(std::ptr::read_unaligned(p.add(12) as *const [u8; 8]))
                            as *const u8;
                    let st_len =
                        u32::from_le_bytes(std::ptr::read_unaligned(p.add(20) as *const [u8; 4]))
                            as usize;
                    let file_st =
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(st_ptr, st_len));

                    if file_e == e && file_st == st {
                        let entry_ptr = u64::from_le_bytes(std::ptr::read_unaligned(
                            p.add(24) as *const [u8; 8]
                        )) as *const u8;
                        let entry_len = u32::from_le_bytes(std::ptr::read_unaligned(
                            p.add(32) as *const [u8; 4]
                        )) as usize;
                        let entry = std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                            entry_ptr, entry_len
                        ));

                        let one = u128::from_le_bytes(std::ptr::read_unaligned(
                            p.add(36) as *const [u8; 16]
                        ));

                        let data_ptr = u64::from_le_bytes(std::ptr::read_unaligned(
                            p.add(52) as *const [u8; 8]
                        ))
                            as *const RandomNestedStructure<'static>;
                        let data_len = u32::from_le_bytes(std::ptr::read_unaligned(
                            p.add(60) as *const [u8; 4]
                        )) as usize;
                        let data = std::slice::from_raw_parts(data_ptr, data_len);

                        return Some(StoredType { entry, one, data });
                    }
                }

                idx = (idx + 1) & self.table_mask;
            }
        }
    }
}

fn serialize_map(map: &FastMap) -> Vec<u8> {
    let count = map.count;
    let table_size = (count * 2).next_power_of_two().max(16);
    let table_bits = table_size.trailing_zeros() as u32;
    let table_mask = table_size - 1;

    let table_byte_size = table_size * SLOT_BYTES;
    let header_size = 16;
    let total_size = header_size + table_byte_size + count * ENTRY_SIZE;
    let mut buf = Vec::with_capacity(total_size);

    buf.extend_from_slice(&MAGIC.to_le_bytes());
    buf.extend_from_slice(&(count as u32).to_le_bytes());
    buf.extend_from_slice(&table_bits.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());

    let table_offset = buf.len();
    buf.resize(header_size + table_byte_size, 0);

    for (key, value) in map.iter() {
        let (e, st) = *key;
        let data_off = (buf.len() - header_size - table_byte_size) as u32;

        buf.extend_from_slice(&(e.as_ptr() as u64).to_le_bytes());
        buf.extend_from_slice(&(e.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(st.as_ptr() as u64).to_le_bytes());
        buf.extend_from_slice(&(st.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(value.entry.as_ptr() as u64).to_le_bytes());
        buf.extend_from_slice(&(value.entry.len() as u32).to_le_bytes());
        buf.extend_from_slice(&value.one.to_le_bytes());
        buf.extend_from_slice(&(value.data.as_ptr() as u64).to_le_bytes());
        buf.extend_from_slice(&(value.data.len() as u32).to_le_bytes());

        let h = hash_key(e, st);
        let mut idx = h as usize & table_mask;
        loop {
            let slot_off = table_offset + idx * SLOT_BYTES;
            let existing = unsafe {
                u64::from_le_bytes(std::ptr::read_unaligned(
                    buf.as_ptr().add(slot_off) as *const [u8; 8]
                ))
            };
            if existing == EMPTY {
                buf[slot_off..slot_off + 8].copy_from_slice(&h.to_le_bytes());
                buf[slot_off + 8..slot_off + 12].copy_from_slice(&data_off.to_le_bytes());
                break;
            }
            idx = (idx + 1) & table_mask;
        }
    }

    buf
}

fn build_fastmap_from_readonly(ro: &ReadOnly) -> FastMap {
    let base = ro.buf.as_ptr();
    let table_size = ro.table_mask + 1;
    let mut map = FastMap::with_capacity(ro.count);

    for i in 0..table_size {
        let slot_off = ro.table_start + i * SLOT_BYTES;
        unsafe {
            let h =
                u64::from_le_bytes(std::ptr::read_unaligned(base.add(slot_off) as *const [u8; 8]));
            if h < 2 {
                continue;
            }

            let data_off = u32::from_le_bytes(std::ptr::read_unaligned(
                base.add(slot_off + 8) as *const [u8; 4]
            )) as usize;

            let p = base.add(ro.data_start + data_off);

            let e_ptr =
                u64::from_le_bytes(std::ptr::read_unaligned(p as *const [u8; 8])) as *const u8;
            let e_len =
                u32::from_le_bytes(std::ptr::read_unaligned(p.add(8) as *const [u8; 4])) as usize;
            let e = std::str::from_utf8_unchecked(std::slice::from_raw_parts(e_ptr, e_len));

            let st_ptr = u64::from_le_bytes(std::ptr::read_unaligned(p.add(12) as *const [u8; 8]))
                as *const u8;
            let st_len =
                u32::from_le_bytes(std::ptr::read_unaligned(p.add(20) as *const [u8; 4])) as usize;
            let st = std::str::from_utf8_unchecked(std::slice::from_raw_parts(st_ptr, st_len));

            let entry_ptr =
                u64::from_le_bytes(std::ptr::read_unaligned(p.add(24) as *const [u8; 8]))
                    as *const u8;
            let entry_len =
                u32::from_le_bytes(std::ptr::read_unaligned(p.add(32) as *const [u8; 4])) as usize;
            let entry =
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(entry_ptr, entry_len));

            let one = u128::from_le_bytes(std::ptr::read_unaligned(p.add(36) as *const [u8; 16]));

            let data_ptr = u64::from_le_bytes(std::ptr::read_unaligned(p.add(52) as *const [u8; 8]))
                as *const RandomNestedStructure<'static>;
            let data_len =
                u32::from_le_bytes(std::ptr::read_unaligned(p.add(60) as *const [u8; 4])) as usize;
            let data = std::slice::from_raw_parts(data_ptr, data_len);

            map.insert_with_hash(h, (e, st), StoredType { entry, one, data });
        }
    }

    map
}

enum Mode {
    ReadOnly(ReadOnly),
    Mutable(FastMap)
}

pub struct CandidateDatabase {
    mode:  Mode,
    path:  PathBuf,
    dirty: bool
}

#[inline(always)]
fn read_file(path: &PathBuf) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len() as usize;
    if len < 16 {
        return None;
    }
    let mut buf = Vec::with_capacity(len);
    unsafe {
        buf.set_len(len);
    }
    file.read_exact(&mut buf).ok()?;
    Some(buf)
}

impl CandidateDatabase {
    fn upgrade_to_mutable(&mut self) {
        let placeholder = Mode::Mutable(FastMap::with_size(16));
        let old = std::mem::replace(&mut self.mode, placeholder);

        if let Mode::ReadOnly(ro) = old {
            let map = build_fastmap_from_readonly(&ro);
            self.mode = Mode::Mutable(map);
        } else {
            self.mode = old;
        }
    }
}

impl Drop for CandidateDatabase {
    fn drop(&mut self) {
        if self.dirty {
            if let Mode::Mutable(map) = &self.mode {
                if let Ok(mut file) = std::fs::File::create(&self.path) {
                    let _ = file.write_all(&serialize_map(map));
                }
            }
        }
    }
}

impl Db<'_> for CandidateDatabase {
    type InitArgs = u8;

    fn new(path: PathBuf, _args: Self::InitArgs) -> Self {
        if let Some(bytes) = read_file(&path) {
            if let Some(ro) = ReadOnly::from_bytes(bytes) {
                return Self { mode: Mode::ReadOnly(ro), path, dirty: false };
            }
        }
        Self { mode: Mode::Mutable(FastMap::with_size(2048)), path, dirty: false }
    }

    fn args() -> Self::InitArgs {
        1
    }
}

impl DbReader<'_> for CandidateDatabase {
    type Data = StoredType<'static>;
    type Key = DatabaseKey<'static>;

    #[inline(always)]
    fn read(&self, key: &Self::Key) -> Option<Self::Data> {
        match &self.mode {
            Mode::ReadOnly(ro) => ro.read(key.e, key.stored_type),
            Mode::Mutable(map) => map.get(key.e, key.stored_type)
        }
    }
}

impl DbWriter<'_> for CandidateDatabase {
    type Data = StoredType<'static>;
    type Key = DatabaseKey<'static>;

    #[inline(always)]
    fn write(&mut self, key: &Self::Key, data: &Self::Data) {
        if matches!(self.mode, Mode::ReadOnly(_)) {
            self.upgrade_to_mutable();
        }
        if let Mode::Mutable(map) = &mut self.mode {
            map.insert((key.e, key.stored_type), *data);
            self.dirty = true;
        }
    }

    #[inline(always)]
    fn remove(&mut self, key: &Self::Key) -> Option<Self::Data> {
        if matches!(self.mode, Mode::ReadOnly(_)) {
            self.upgrade_to_mutable();
        }
        if let Mode::Mutable(map) = &mut self.mode {
            let removed = map.remove(key.e, key.stored_type);
            if removed.is_some() {
                self.dirty = true;
            }
            removed
        } else {
            None
        }
    }
}
