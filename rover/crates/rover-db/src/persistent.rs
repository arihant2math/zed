//! On-disk caches that survive restarts, the counterpart of IntelliJ's persistent stub storage
//! and of the persistent `MacroExpansionSharedCache`: reopening an unchanged workspace takes the
//! stubs of library files and the macro expansions from disk instead of parsing and expanding
//! everything again.
//!
//! A [`PersistentCache`] is a single file of content-addressed blobs. The file name embeds a
//! fingerprint of everything the blobs depend on besides their keys (e.g. the rustc version and
//! the hash of `Cargo.lock`), so a changed toolchain or dependency set starts a fresh cache and
//! the files of other fingerprints are deleted.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use dashmap::DashMap;
use parking_lot::{Mutex, RwLock};
use rover_base::stdext::HashCode;
use rustc_hash::{FxBuildHasher, FxHashMap};

const MAGIC: &[u8; 8] = b"ROVERPC\0";

/// Bumped whenever the container format changes.
const FORMAT_VERSION: u32 = 1;

const HEADER_LEN: usize = MAGIC.len() + 4 + HashCode::ARRAY_LEN + 4;

/// A blob in the cache file.
struct StoredEntry {
    offset: u64,
    len: u32,
    /// Whether the entry was read or written in this session; unused entries are dropped by the
    /// next [`PersistentCache::save`].
    used: AtomicBool,
}

/// The blobs in the cache file, which are read on demand.
#[derive(Default)]
struct Stored {
    file: Option<File>,
    entries: FxHashMap<HashCode, StoredEntry>,
}

impl Stored {
    fn read(&self, entry: &StoredEntry) -> io::Result<Vec<u8>> {
        let file = self
            .file
            .as_ref()
            .ok_or_else(|| io::Error::other("the cache file is not open"))?;
        let mut blob = vec![0; entry.len as usize];
        read_exact_at(file, &mut blob, entry.offset)?;
        Ok(blob)
    }
}

/// Counters of a [`PersistentCache`] since it was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PersistentCacheStats {
    /// The number of entries read from disk.
    pub loaded: usize,
    /// The number of entries added in this session.
    pub added: usize,
    pub hits: u64,
    pub misses: u64,
}

/// A file-backed map from content hashes to byte blobs. Only the positions of the blobs in the
/// file are kept in memory; blobs are read on demand, and those added in this session are kept
/// in memory until [`PersistentCache::save`] writes them to the file.
///
/// Entries are never invalidated: a key must identify its value, given the fingerprint of the
/// cache. Entries that are not used during a session are dropped when the cache is saved, so
/// the file holds what the last session needed.
pub struct PersistentCache {
    path: PathBuf,
    fingerprint: HashCode,
    stored: RwLock<Stored>,
    added: DashMap<HashCode, Box<[u8]>, FxBuildHasher>,
    loaded_count: usize,
    added_count: AtomicUsize,
    /// Serializes the saves.
    saving: Mutex<()>,
    dirty: AtomicBool,
    pruned: AtomicBool,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl PersistentCache {
    /// Opens the cache `name` with `fingerprint` in `dir`, starting empty if the file does not
    /// exist or is unreadable. Cache files with the same name and other fingerprints are deleted.
    pub fn open(dir: &Path, name: &str, fingerprint: HashCode) -> PersistentCache {
        let path = dir.join(format!("{name}-{fingerprint}.bin"));
        delete_stale_files(dir, name, &path);
        let stored = match File::open(&path) {
            Ok(file) => match read_entries(&file, fingerprint) {
                Ok(Some(entries)) => Stored {
                    file: Some(file),
                    entries,
                },
                Ok(None) => {
                    tracing::warn!("ignoring the corrupted cache {}", path.display());
                    Stored::default()
                }
                Err(error) => {
                    tracing::warn!("failed to read the cache {}: {error}", path.display());
                    Stored::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Stored::default(),
            Err(error) => {
                tracing::warn!("failed to read the cache {}: {error}", path.display());
                Stored::default()
            }
        };
        PersistentCache {
            path,
            fingerprint,
            loaded_count: stored.entries.len(),
            stored: RwLock::new(stored),
            added: DashMap::default(),
            added_count: AtomicUsize::new(0),
            saving: Mutex::new(()),
            dirty: AtomicBool::new(false),
            pruned: AtomicBool::new(false),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn fingerprint(&self) -> HashCode {
        self.fingerprint
    }

    /// Decodes the blob of `key`. A blob that `decode` rejects counts as a miss and is dropped
    /// by the next save.
    pub fn get<T>(&self, key: HashCode, decode: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        // Added blobs move to the stored ones when they are saved, so they are looked up first.
        let value = match self.added.get(&key) {
            Some(blob) => decode(&blob),
            None => self.get_stored(key, decode),
        };
        let counter = if value.is_some() {
            &self.hits
        } else {
            &self.misses
        };
        counter.fetch_add(1, Ordering::Relaxed);
        value
    }

    fn get_stored<T>(&self, key: HashCode, decode: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        let blob = {
            let stored = self.stored.read();
            let entry = stored.entries.get(&key)?;
            match stored.read(entry) {
                Ok(blob) => blob,
                Err(error) => {
                    tracing::warn!("failed to read the cache {}: {error}", self.path.display());
                    return None;
                }
            }
        };
        let value = decode(&blob)?;
        if let Some(entry) = self.stored.read().entries.get(&key) {
            entry.used.store(true, Ordering::Relaxed);
        }
        Some(value)
    }

    pub fn contains(&self, key: HashCode) -> bool {
        self.added.contains_key(&key) || self.stored.read().entries.contains_key(&key)
    }

    /// Stores `value` under `key` unless the key is already present.
    pub fn insert(&self, key: HashCode, value: impl Into<Box<[u8]>>) {
        if let Some(entry) = self.stored.read().entries.get(&key) {
            entry.used.store(true, Ordering::Relaxed);
            return;
        }
        if self.added.contains_key(&key) {
            return;
        }
        if self.added.insert(key, value.into()).is_none() {
            self.added_count.fetch_add(1, Ordering::Relaxed);
        }
        self.dirty.store(true, Ordering::Release);
    }

    pub fn len(&self) -> usize {
        let stored = self.stored.read();
        stored.entries.len()
            + self
                .added
                .iter()
                .filter(|entry| !stored.entries.contains_key(entry.key()))
                .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn stats(&self) -> PersistentCacheStats {
        PersistentCacheStats {
            loaded: self.loaded_count,
            added: self.added_count.load(Ordering::Relaxed),
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
        }
    }

    /// Writes the entries used or added in this session to disk, atomically replacing the
    /// cache file, and releases the memory of the added entries. Returns `false` if the file
    /// is already up to date.
    pub fn save(&self) -> io::Result<bool> {
        let _saving = self.saving.lock();
        let has_unused = !self.pruned.load(Ordering::Acquire)
            && self
                .stored
                .read()
                .entries
                .values()
                .any(|entry| !entry.used.load(Ordering::Relaxed));
        if !self.dirty.swap(false, Ordering::AcqRel) && !has_unused {
            return Ok(false);
        }
        let result = self.write_file();
        match &result {
            Ok(()) => self.pruned.store(true, Ordering::Release),
            Err(_) => self.dirty.store(true, Ordering::Release),
        }
        result.map(|()| true)
    }

    fn write_file(&self) -> io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let temp_path = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let written = self.write_entries(&temp_path).and_then(|(added, entries)| {
            fs::rename(&temp_path, &self.path)?;
            let file = File::open(&self.path)?;
            Ok((added, entries, file))
        });
        let (added, entries, file) = match written {
            Ok(written) => written,
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        *self.stored.write() = Stored {
            file: Some(file),
            entries,
        };
        for key in added {
            self.added.remove(&key);
        }
        Ok(())
    }

    /// Writes the used and the added entries to `path`, returning the keys of the added
    /// entries and the entries of the written file.
    fn write_entries(
        &self,
        path: &Path,
    ) -> io::Result<(Vec<HashCode>, FxHashMap<HashCode, StoredEntry>)> {
        enum Source {
            Stored(u64, u32),
            Added,
        }
        let stored = self.stored.read();
        let mut sources: Vec<(HashCode, Source)> = stored
            .entries
            .iter()
            .filter(|(_, entry)| entry.used.load(Ordering::Relaxed))
            .map(|(key, entry)| (*key, Source::Stored(entry.offset, entry.len)))
            .collect();
        let added: Vec<HashCode> = self
            .added
            .iter()
            .map(|entry| *entry.key())
            .filter(|key| !stored.entries.contains_key(key))
            .collect();
        sources.extend(added.iter().map(|key| (*key, Source::Added)));
        sources.sort_unstable_by_key(|(key, _)| *key);

        let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
        out.write_all(MAGIC)?;
        out.write_all(&FORMAT_VERSION.to_le_bytes())?;
        out.write_all(self.fingerprint.as_bytes())?;
        out.write_all(&u32_len(sources.len())?.to_le_bytes())?;
        let mut offset = HEADER_LEN as u64;
        let mut entries = FxHashMap::with_capacity_and_hasher(sources.len(), FxBuildHasher);
        let mut buf = Vec::new();
        for (key, source) in sources {
            let added_blob;
            let blob: &[u8] = match source {
                Source::Stored(offset, len) => {
                    let file = stored
                        .file
                        .as_ref()
                        .ok_or_else(|| io::Error::other("the cache file is not open"))?;
                    buf.resize(len as usize, 0);
                    read_exact_at(file, &mut buf, offset)?;
                    &buf
                }
                Source::Added => {
                    added_blob = self.added.get(&key).ok_or_else(|| {
                        io::Error::other("an added entry disappeared while saving")
                    })?;
                    &added_blob
                }
            };
            let len = u32_len(blob.len())?;
            out.write_all(key.as_bytes())?;
            out.write_all(&len.to_le_bytes())?;
            out.write_all(blob)?;
            offset += (HashCode::ARRAY_LEN + 4) as u64;
            entries.insert(
                key,
                StoredEntry {
                    offset,
                    len,
                    used: AtomicBool::new(true),
                },
            );
            offset += u64::from(len);
        }
        out.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_data()?;
        Ok((added, entries))
    }
}

impl std::fmt::Debug for PersistentCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersistentCache")
            .field("path", &self.path)
            .field("stats", &self.stats())
            .finish()
    }
}

fn u32_len(len: usize) -> io::Result<u32> {
    u32::try_from(len).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "cache too large"))
}

/// Reads the exact number of bytes required to fill `buf` from `offset` of `file`, without
/// moving its cursor, so the file may be read by several threads at once.
pub fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
    }
    #[cfg(windows)]
    {
        let mut buf = buf;
        let mut offset = offset;
        while !buf.is_empty() {
            match std::os::windows::fs::FileExt::seek_read(file, buf, offset) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(read) => {
                    buf = &mut buf[read..];
                    offset += read as u64;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// The positions of the blobs in a cache file, `None` if the file is not a cache of
/// `fingerprint` or is corrupted.
fn read_entries(
    file: &File,
    fingerprint: HashCode,
) -> io::Result<Option<FxHashMap<HashCode, StoredEntry>>> {
    let file_len = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(1 << 16, file);
    let mut header = [0; HEADER_LEN];
    if !read_or_eof(&mut reader, &mut header)? {
        return Ok(None);
    }
    let (magic, rest) = header.split_at(MAGIC.len());
    let (version, rest) = rest.split_at(4);
    let (file_fingerprint, count) = rest.split_at(HashCode::ARRAY_LEN);
    if magic != MAGIC
        || version != FORMAT_VERSION.to_le_bytes()
        || HashCode::from_byte_array(file_fingerprint) != Some(fingerprint)
    {
        return Ok(None);
    }
    let count = u32::from_le_bytes(count.try_into().unwrap_or_default()) as usize;
    let mut entries =
        FxHashMap::with_capacity_and_hasher(count.min(file_len as usize / 36), FxBuildHasher);
    let mut offset = HEADER_LEN as u64;
    let mut entry_header = [0; HashCode::ARRAY_LEN + 4];
    for _ in 0..count {
        if !read_or_eof(&mut reader, &mut entry_header)? {
            return Ok(None);
        }
        let (key, len) = entry_header.split_at(HashCode::ARRAY_LEN);
        let Some(key) = HashCode::from_byte_array(key) else {
            return Ok(None);
        };
        let len = u32::from_le_bytes(len.try_into().unwrap_or_default());
        offset += entry_header.len() as u64;
        if offset + u64::from(len) > file_len {
            return Ok(None);
        }
        reader.seek_relative(i64::from(len))?;
        entries.insert(
            key,
            StoredEntry {
                offset,
                len,
                used: AtomicBool::new(false),
            },
        );
        offset += u64::from(len);
    }
    Ok((offset == file_len).then_some(entries))
}

/// Fills `buf`, `false` if the reader ends before.
fn read_or_eof(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<bool> {
    match reader.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

fn delete_stale_files(dir: &Path, name: &str, current: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("{name}-");
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let is_stale = path != current
            && entry.file_name().to_str().is_some_and(|file_name| {
                file_name.starts_with(&prefix)
                    && file_name.ends_with(".bin")
                    && HashCode::from_hex_string(&file_name[prefix.len()..file_name.len() - 4])
                        .is_some()
            });
        if is_stale && let Err(error) = fs::remove_file(&path) {
            tracing::warn!(
                "failed to delete the stale cache {}: {error}",
                path.display()
            );
        }
    }
}

/// How the values missing in memory were obtained by a cache backed by a [`PersistentCache`]:
/// computed, or loaded from disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LoadMetrics {
    pub computed: u64,
    pub computed_time: Duration,
    pub loaded: u64,
    pub loaded_time: Duration,
}

/// Records [`LoadMetrics`] from many threads.
#[derive(Debug, Default)]
pub struct LoadMetricsRecorder {
    computed: AtomicU64,
    computed_nanos: AtomicU64,
    loaded: AtomicU64,
    loaded_nanos: AtomicU64,
}

impl LoadMetricsRecorder {
    /// Records a value computed since `start`.
    pub fn computed(&self, start: Instant) {
        record(&self.computed, &self.computed_nanos, start);
    }

    /// Records a value loaded since `start`.
    pub fn loaded(&self, start: Instant) {
        record(&self.loaded, &self.loaded_nanos, start);
    }

    pub fn get(&self) -> LoadMetrics {
        LoadMetrics {
            computed: self.computed.load(Ordering::Relaxed),
            computed_time: Duration::from_nanos(self.computed_nanos.load(Ordering::Relaxed)),
            loaded: self.loaded.load(Ordering::Relaxed),
            loaded_time: Duration::from_nanos(self.loaded_nanos.load(Ordering::Relaxed)),
        }
    }
}

fn record(count: &AtomicU64, nanos: &AtomicU64, start: Instant) {
    count.fetch_add(1, Ordering::Relaxed);
    let elapsed = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
    nanos.fetch_add(elapsed, Ordering::Relaxed);
}

/// A fast 128-bit fingerprint of `bytes` (and their length) for content-addressed cache keys of
/// large inputs such as the texts of all library files, which are hashed on every start.
///
/// It is not cryptographic: it detects accidental changes, like edits of a file, but not
/// crafted collisions.
pub fn content_hash(bytes: &[u8]) -> HashCode {
    const K1: u64 = 0x9E37_79B9_7F4A_7C15;
    const K2: u64 = 0xC2B2_AE3D_27D4_EB4F;
    let mut a = K2;
    let mut b = K1;
    let (blocks, tail) = bytes.as_chunks::<16>();
    for block in blocks {
        let (first, second) = block.split_at(8);
        let first = u64::from_le_bytes(first.try_into().unwrap_or_default());
        let second = u64::from_le_bytes(second.try_into().unwrap_or_default());
        a = (a ^ first).wrapping_mul(K1).rotate_left(31) ^ second;
        b = (b ^ second).wrapping_mul(K2).rotate_left(29) ^ first;
    }
    let mut last = [0u8; 16];
    last[..tail.len()].copy_from_slice(tail);
    let (first, second) = last.split_at(8);
    a = (a ^ u64::from_le_bytes(first.try_into().unwrap_or_default())).wrapping_mul(K1);
    b = (b ^ u64::from_le_bytes(second.try_into().unwrap_or_default())).wrapping_mul(K2);
    let len = bytes.len() as u64;
    let a = fmix64(a ^ len ^ b.rotate_left(17));
    let b = fmix64(b ^ a);
    let mut hash = [0u8; HashCode::ARRAY_LEN];
    hash[..8].copy_from_slice(&a.to_le_bytes());
    hash[8..16].copy_from_slice(&b.to_le_bytes());
    hash[16..].copy_from_slice(&(len as u32).to_le_bytes());
    HashCode::from_byte_array(&hash).expect("invariant: the hash has the length of a HashCode")
}

/// The finalizer of MurmurHash3, which makes every bit of the result depend on every input bit.
fn fmix64(mut value: u64) -> u64 {
    value ^= value >> 33;
    value = value.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    value ^= value >> 33;
    value = value.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    value ^ (value >> 33)
}

/// A compact binary encoder for the blobs of a [`PersistentCache`]: integers are LEB128
/// variable-length encoded.
#[derive(Debug, Default)]
pub struct ByteWriter {
    buf: Vec<u8>,
}

impl ByteWriter {
    pub fn new() -> ByteWriter {
        ByteWriter::default()
    }

    pub fn write_u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    pub fn write_bool(&mut self, value: bool) {
        self.buf.push(u8::from(value));
    }

    pub fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    pub fn write_u64(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.buf.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.buf.push(value as u8);
    }

    pub fn write_i64(&mut self, value: i64) {
        self.write_u64(((value << 1) ^ (value >> 63)) as u64);
    }

    pub fn write_f64(&mut self, value: f64) {
        self.buf.extend_from_slice(&value.to_bits().to_le_bytes());
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn write_str(&mut self, value: &str) {
        self.write_u64(value.len() as u64);
        self.buf.extend_from_slice(value.as_bytes());
    }

    pub fn write_opt_str(&mut self, value: Option<&str>) {
        match value {
            Some(value) => {
                self.write_bool(true);
                self.write_str(value);
            }
            None => self.write_bool(false),
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn finish(self) -> Vec<u8> {
        self.buf
    }
}

/// The decoder of [`ByteWriter`] output. Every read returns `None` on malformed input.
#[derive(Debug, Clone)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
}

impl<'a> ByteReader<'a> {
    pub fn new(bytes: &'a [u8]) -> ByteReader<'a> {
        ByteReader { bytes }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn read_u8(&mut self) -> Option<u8> {
        let (&first, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        Some(first)
    }

    pub fn read_bool(&mut self) -> Option<bool> {
        match self.read_u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn read_u32(&mut self) -> Option<u32> {
        u32::try_from(self.read_u64()?).ok()
    }

    pub fn read_u64(&mut self) -> Option<u64> {
        let (&first, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        if first < 0x80 {
            return Some(u64::from(first));
        }
        let mut value = u64::from(first & 0x7F);
        let mut shift = 7;
        while shift < 64 {
            let byte = self.read_u8()?;
            value |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
            shift += 7;
        }
        None
    }

    pub fn read_i64(&mut self) -> Option<i64> {
        let value = self.read_u64()?;
        Some((value >> 1) as i64 ^ -((value & 1) as i64))
    }

    pub fn read_f64(&mut self) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(self.read_array()?)))
    }

    pub fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        if len > self.bytes.len() {
            return None;
        }
        let (bytes, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Some(bytes)
    }

    pub fn read_array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.read_bytes(N)?.try_into().ok()
    }

    pub fn read_str(&mut self) -> Option<&'a str> {
        let len = usize::try_from(self.read_u64()?).ok()?;
        std::str::from_utf8(self.read_bytes(len)?).ok()
    }

    pub fn read_opt_str(&mut self) -> Option<Option<&'a str>> {
        if self.read_bool()? {
            self.read_str().map(Some)
        } else {
            Some(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> HashCode {
        HashCode::compute(name)
    }

    fn read(cache: &PersistentCache, name: &str) -> Option<Vec<u8>> {
        cache.get(key(name), |bytes| Some(bytes.to_vec()))
    }

    #[test]
    fn byte_codec_round_trip() {
        let mut writer = ByteWriter::new();
        writer.write_u8(7);
        writer.write_bool(true);
        writer.write_u32(u32::MAX);
        writer.write_u64(300);
        writer.write_i64(-5);
        writer.write_i64(i64::MIN);
        writer.write_f64(1.5);
        writer.write_str("héllo");
        writer.write_opt_str(None);
        writer.write_opt_str(Some(""));
        let bytes = writer.finish();
        let mut reader = ByteReader::new(&bytes);
        assert_eq!(reader.read_u8(), Some(7));
        assert_eq!(reader.read_bool(), Some(true));
        assert_eq!(reader.read_u32(), Some(u32::MAX));
        assert_eq!(reader.read_u64(), Some(300));
        assert_eq!(reader.read_i64(), Some(-5));
        assert_eq!(reader.read_i64(), Some(i64::MIN));
        assert_eq!(reader.read_f64(), Some(1.5));
        assert_eq!(reader.read_str(), Some("héllo"));
        assert_eq!(reader.read_opt_str(), Some(None));
        assert_eq!(reader.read_opt_str(), Some(Some("")));
        assert!(reader.is_empty());
        assert_eq!(reader.read_u8(), None);
        assert_eq!(ByteReader::new(&[0x80]).read_u64(), None);
        assert_eq!(ByteReader::new(&[2]).read_bool(), None);
    }

    #[test]
    fn content_hash_detects_changes() {
        let text = "fn main() { println!(\"hello\"); }\n".repeat(10);
        let hash = content_hash(text.as_bytes());
        assert_eq!(hash, content_hash(text.clone().as_bytes()));
        let mut hashes = vec![hash, content_hash(b""), content_hash(&text.as_bytes()[1..])];
        for index in [0, 7, 8, 15, 16, text.len() - 1] {
            let mut changed = text.clone().into_bytes();
            changed[index] ^= 1;
            hashes.push(content_hash(&changed));
        }
        let mut swapped = text.clone().into_bytes();
        swapped.swap(0, 8);
        hashes.push(content_hash(&swapped));
        let count = hashes.len();
        hashes.sort();
        hashes.dedup();
        assert_eq!(hashes.len(), count);
    }

    #[test]
    fn save_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let fingerprint = key("rustc 1.0");
        let cache = PersistentCache::open(dir.path(), "macros", fingerprint);
        assert!(cache.is_empty());
        assert_eq!(read(&cache, "a"), None);
        cache.insert(key("a"), b"first".to_vec());
        cache.insert(key("b"), b"second".to_vec());
        cache.insert(key("a"), b"ignored".to_vec());
        assert_eq!(read(&cache, "a").as_deref(), Some(&b"first"[..]));
        assert!(cache.save().unwrap());
        assert!(!cache.save().unwrap());

        let reopened = PersistentCache::open(dir.path(), "macros", fingerprint);
        assert_eq!(reopened.stats().loaded, 2);
        assert_eq!(read(&reopened, "a").as_deref(), Some(&b"first"[..]));
        assert_eq!(read(&reopened, "b").as_deref(), Some(&b"second"[..]));
        assert_eq!(read(&reopened, "c"), None);
        assert_eq!(
            reopened.stats(),
            PersistentCacheStats {
                loaded: 2,
                added: 0,
                hits: 2,
                misses: 1,
            }
        );
        // Everything was used, nothing was added
        assert!(!reopened.save().unwrap());
    }

    #[test]
    fn saved_entries_are_read_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let fingerprint = key("rustc 1.0");
        let cache = PersistentCache::open(dir.path(), "macros", fingerprint);
        cache.insert(key("a"), b"first".to_vec());
        assert!(cache.save().unwrap());
        assert!(cache.added.is_empty());
        assert_eq!(cache.len(), 1);
        assert_eq!(read(&cache, "a").as_deref(), Some(&b"first"[..]));

        cache.insert(key("b"), b"second".to_vec());
        cache.insert(key("a"), b"ignored".to_vec());
        assert_eq!(cache.len(), 2);
        assert!(cache.save().unwrap());
        assert!(!cache.save().unwrap());
        assert_eq!(read(&cache, "a").as_deref(), Some(&b"first"[..]));
        assert_eq!(read(&cache, "b").as_deref(), Some(&b"second"[..]));

        let reopened = PersistentCache::open(dir.path(), "macros", fingerprint);
        assert_eq!(reopened.stats().loaded, 2);
        assert_eq!(read(&reopened, "b").as_deref(), Some(&b"second"[..]));
    }

    #[test]
    fn unused_entries_are_dropped_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let fingerprint = key("rustc 1.0");
        let cache = PersistentCache::open(dir.path(), "stubs", fingerprint);
        cache.insert(key("used"), b"1".to_vec());
        cache.insert(key("unused"), b"2".to_vec());
        cache.save().unwrap();

        let reopened = PersistentCache::open(dir.path(), "stubs", fingerprint);
        assert!(read(&reopened, "used").is_some());
        // A blob rejected by the decoder is not kept either
        assert_eq!(reopened.get(key("unused"), |_| None::<()>), None);
        reopened.insert(key("new"), b"3".to_vec());
        assert!(reopened.save().unwrap());

        let reopened = PersistentCache::open(dir.path(), "stubs", fingerprint);
        assert_eq!(reopened.stats().loaded, 2);
        assert!(reopened.contains(key("used")));
        assert!(reopened.contains(key("new")));
        assert!(!reopened.contains(key("unused")));
    }

    #[test]
    fn other_fingerprints_are_deleted_and_corrupted_files_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let old = PersistentCache::open(dir.path(), "macros", key("rustc 1.0"));
        old.insert(key("a"), b"x".to_vec());
        old.save().unwrap();
        let other_name = PersistentCache::open(dir.path(), "stubs", key("rustc 1.0"));
        other_name.insert(key("a"), b"x".to_vec());
        other_name.save().unwrap();

        let new = PersistentCache::open(dir.path(), "macros", key("rustc 2.0"));
        assert!(new.is_empty());
        assert!(!old.path().exists());
        assert!(other_name.path().exists());

        fs::write(new.path(), b"ROVERPC\0garbage").unwrap();
        let corrupted = PersistentCache::open(dir.path(), "macros", key("rustc 2.0"));
        assert!(corrupted.is_empty());
        let mut truncated = fs::read(other_name.path()).unwrap();
        truncated.pop();
        fs::write(other_name.path(), truncated).unwrap();
        assert!(PersistentCache::open(dir.path(), "stubs", key("rustc 1.0")).is_empty());
    }
}
