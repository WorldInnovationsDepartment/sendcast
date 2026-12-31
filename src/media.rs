//! Media: streamed in, stored once under its SHA-256, streamed out (design decision 6).
//! Type detection reads the first bytes; dimensions and duration come from small header parsers.
//! No file is ever held whole in memory.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::error::{Error, ErrorKind, Problem, Result};
use crate::store::Store;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Video,
    /// A PDF document (a LinkedIn carousel).
    Document,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Image => "image",
            MediaKind::Video => "video",
            MediaKind::Document => "document",
        }
    }
    pub fn parse(s: &str) -> Option<MediaKind> {
        match s {
            "image" => Some(MediaKind::Image),
            "video" => Some(MediaKind::Video),
            "document" => Some(MediaKind::Document),
            _ => None,
        }
    }
}

pub const SUPPORTED: &str = "JPEG, PNG, WebP and GIF images; MP4 and MOV video; PDF documents";

/// What the header of a file says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Probe {
    pub mime: &'static str,
    pub ext: &'static str,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
}

impl Probe {
    pub fn kind(&self) -> MediaKind {
        kind_of(self.mime)
    }
}

/// The media kind of a detected type.
pub fn kind_of(mime: &str) -> MediaKind {
    if mime.starts_with("video/") {
        MediaKind::Video
    } else if mime == "application/pdf" {
        MediaKind::Document
    } else {
        MediaKind::Image
    }
}

/// Detect the type from the first bytes. `None` when it is neither a supported image, a video nor
/// a PDF document.
pub fn sniff(head: &[u8]) -> Option<(&'static str, &'static str)> {
    if head.starts_with(b"%PDF-") {
        return Some(("application/pdf", "pdf"));
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("image/jpeg", "jpg"));
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(("image/png", "png"));
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some(("image/webp", "webp"));
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Some(("image/gif", "gif"));
    }
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        if &head[8..12] == b"qt  " {
            return Some(("video/quicktime", "mov"));
        }
        return Some(("video/mp4", "mp4"));
    }
    None
}

/// Read type, dimensions and duration from a file's header without decoding it.
pub fn probe_file(path: &Path) -> Result<Option<Probe>> {
    let mut f = std::fs::File::open(path)?;
    let mut head = vec![0u8; 64 * 1024];
    let n = read_up_to(&mut f, &mut head)?;
    head.truncate(n);
    let Some((mime, ext)) = sniff(&head) else { return Ok(None) };
    let mut p = Probe { mime, ext, ..Default::default() };
    match mime {
        "image/png" if head.len() >= 24 => {
            p.width = Some(u32::from_be_bytes(head[16..20].try_into().unwrap()));
            p.height = Some(u32::from_be_bytes(head[20..24].try_into().unwrap()));
        }
        "image/gif" if head.len() >= 10 => {
            p.width = Some(u16::from_le_bytes([head[6], head[7]]) as u32);
            p.height = Some(u16::from_le_bytes([head[8], head[9]]) as u32);
        }
        "image/webp" => {
            if let Some((w, h)) = webp_size(&head) {
                p.width = Some(w);
                p.height = Some(h);
            }
        }
        "application/pdf" => {}
        "image/jpeg" => {
            f.seek(SeekFrom::Start(0))?;
            let Some(size) = unless_truncated(jpeg_size(&mut f))? else { return Ok(None) };
            if let Some((w, h)) = size {
                p.width = Some(w);
                p.height = Some(h);
            }
        }
        _ => {
            f.seek(SeekFrom::Start(0))?;
            let len = f.metadata()?.len();
            let Some(info) = unless_truncated(mp4_info(&mut f, len))? else { return Ok(None) };
            p.width = info.width;
            p.height = info.height;
            p.duration_ms = info.duration_ms;
        }
    }
    Ok(Some(p))
}

/// `None` for a file that starts like a known type but ends inside its header: not usable.
fn unless_truncated<T>(r: std::io::Result<T>) -> std::io::Result<Option<T>> {
    match r {
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
        r => r.map(Some),
    }
}

fn read_up_to(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        let r = f.read(&mut buf[n..])?;
        if r == 0 {
            break;
        }
        n += r;
    }
    Ok(n)
}

fn webp_size(h: &[u8]) -> Option<(u32, u32)> {
    if h.len() < 30 {
        return None;
    }
    match &h[12..16] {
        b"VP8 " => {
            // Frame tag (3) + start code (3), then 14-bit width and height.
            let w = u16::from_le_bytes([h[26], h[27]]) & 0x3FFF;
            let ht = u16::from_le_bytes([h[28], h[29]]) & 0x3FFF;
            Some((w as u32, ht as u32))
        }
        b"VP8L" => {
            let b = &h[21..25];
            let w = 1 + (((b[1] as u32 & 0x3F) << 8) | b[0] as u32);
            let ht = 1 + (((b[3] as u32 & 0x0F) << 10) | ((b[2] as u32) << 2) | ((b[1] as u32 & 0xC0) >> 6));
            Some((w, ht))
        }
        b"VP8X" => {
            let w = 1 + (h[24] as u32 | (h[25] as u32) << 8 | (h[26] as u32) << 16);
            let ht = 1 + (h[27] as u32 | (h[28] as u32) << 8 | (h[29] as u32) << 16);
            Some((w, ht))
        }
        _ => None,
    }
}

/// Walk JPEG segments until a start-of-frame marker.
fn jpeg_size(f: &mut (impl Read + Seek)) -> std::io::Result<Option<(u32, u32)>> {
    let mut b2 = [0u8; 2];
    f.read_exact(&mut b2)?; // SOI
    loop {
        let mut m = [0u8; 1];
        // Skip fill bytes up to the marker.
        loop {
            if f.read(&mut m)? == 0 {
                return Ok(None);
            }
            if m[0] == 0xFF {
                break;
            }
        }
        let mut marker = [0u8; 1];
        loop {
            if f.read(&mut marker)? == 0 {
                return Ok(None);
            }
            if marker[0] != 0xFF {
                break;
            }
        }
        let mk = marker[0];
        if mk == 0xD8 || (0xD0..=0xD7).contains(&mk) || mk == 0x01 {
            continue;
        }
        if mk == 0xD9 || mk == 0xDA {
            return Ok(None);
        }
        f.read_exact(&mut b2)?;
        let len = u16::from_be_bytes(b2) as i64;
        let is_sof = (0xC0..=0xCF).contains(&mk) && !matches!(mk, 0xC4 | 0xC8 | 0xCC);
        if is_sof {
            let mut sof = [0u8; 5];
            f.read_exact(&mut sof)?;
            let h = u16::from_be_bytes([sof[1], sof[2]]) as u32;
            let w = u16::from_be_bytes([sof[3], sof[4]]) as u32;
            return Ok(Some((w, h)));
        }
        f.seek(SeekFrom::Current(len - 2))?;
    }
}

#[derive(Default, Debug)]
struct Mp4Info {
    width: Option<u32>,
    height: Option<u32>,
    duration_ms: Option<u64>,
}

/// Walk ISO-BMFF boxes, reading only headers: `moov/mvhd` for duration, `moov/trak/tkhd` for size.
fn mp4_info(f: &mut (impl Read + Seek), len: u64) -> std::io::Result<Mp4Info> {
    let mut info = Mp4Info::default();
    walk_boxes(f, 0, len, 0, &mut info)?;
    Ok(info)
}

fn walk_boxes(
    f: &mut (impl Read + Seek),
    start: u64,
    end: u64,
    depth: u32,
    info: &mut Mp4Info,
) -> std::io::Result<()> {
    let mut pos = start;
    while pos + 8 <= end && depth < 6 {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 8];
        if read_up_to(f, &mut h)? < 8 {
            break;
        }
        let mut size = u32::from_be_bytes(h[0..4].try_into().unwrap()) as u64;
        let typ = [h[4], h[5], h[6], h[7]];
        let mut header = 8u64;
        if size == 1 {
            let mut ext = [0u8; 8];
            f.read_exact(&mut ext)?;
            size = u64::from_be_bytes(ext);
            header = 16;
        } else if size == 0 {
            size = end - pos;
        }
        if size < header {
            break;
        }
        let body = pos + header;
        match &typ {
            b"moov" | b"trak" => walk_boxes(f, body, pos + size, depth + 1, info)?,
            b"mvhd" => {
                let mut b = [0u8; 32];
                let n = read_up_to(f, &mut b)?;
                if n >= 20 {
                    let (timescale, duration) = if b[0] == 1 && n >= 32 {
                        (
                            u32::from_be_bytes(b[20..24].try_into().unwrap()) as u64,
                            u64::from_be_bytes(b[24..32].try_into().unwrap()),
                        )
                    } else {
                        (
                            u32::from_be_bytes(b[12..16].try_into().unwrap()) as u64,
                            u32::from_be_bytes(b[16..20].try_into().unwrap()) as u64,
                        )
                    };
                    if let Some(ms) = duration.saturating_mul(1000).checked_div(timescale) {
                        info.duration_ms = Some(ms);
                    }
                }
            }
            b"tkhd" => {
                let mut b = [0u8; 92];
                let n = read_up_to(f, &mut b)?;
                let off = if b[0] == 1 { 88 } else { 76 };
                if n >= off + 8 {
                    let w = u32::from_be_bytes(b[off..off + 4].try_into().unwrap()) >> 16;
                    let h = u32::from_be_bytes(b[off + 4..off + 8].try_into().unwrap()) >> 16;
                    if w > 0 && h > 0 && info.width.is_none() {
                        info.width = Some(w);
                        info.height = Some(h);
                    }
                }
            }
            _ => {}
        }
        pos += size;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Chunk reader

/// Reads a file in fixed-size chunks; memory use is one buffer whatever the file size.
pub struct ChunkReader {
    file: tokio::fs::File,
    chunk: usize,
    pub size: u64,
    /// Bytes left to read when only a range of the file is read.
    left: Option<u64>,
}

impl ChunkReader {
    pub async fn open(path: &Path, chunk: usize) -> std::io::Result<ChunkReader> {
        let file = tokio::fs::File::open(path).await?;
        let size = file.metadata().await?.len();
        Ok(ChunkReader { file, chunk: chunk.clamp(64 * 1024, 8 * 1024 * 1024), size, left: None })
    }

    /// Read only `len` bytes starting at `start` (one part of an upload in parts).
    pub async fn open_range(path: &Path, chunk: usize, start: u64, len: u64) -> std::io::Result<ChunkReader> {
        use tokio::io::AsyncSeekExt;
        let mut r = ChunkReader::open(path, chunk).await?;
        r.file.seek(std::io::SeekFrom::Start(start)).await?;
        r.left = Some(len.min(r.size.saturating_sub(start)));
        Ok(r)
    }

    /// The next chunk, or `None` at the end.
    pub async fn next_chunk(&mut self) -> std::io::Result<Option<Bytes>> {
        let want = match self.left {
            Some(0) => return Ok(None),
            Some(left) => (left as usize).min(self.chunk),
            None => self.chunk,
        };
        let mut buf = vec![0u8; want];
        let mut n = 0;
        while n < buf.len() {
            let r = self.file.read(&mut buf[n..]).await?;
            if r == 0 {
                break;
            }
            n += r;
        }
        if n == 0 {
            return Ok(None);
        }
        buf.truncate(n);
        if let Some(left) = self.left.as_mut() {
            *left -= n as u64;
        }
        Ok(Some(Bytes::from(buf)))
    }

    /// The rest of the file as a stream of chunks, for streaming request bodies.
    pub fn into_stream(self) -> impl Stream<Item = std::io::Result<Bytes>> + Send + 'static {
        futures_util::stream::unfold(self, |mut r| async move {
            match r.next_chunk().await {
                Ok(Some(b)) => Some((Ok(b), r)),
                Ok(None) => None,
                Err(e) => Some((Err(e), r)),
            }
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Stored media

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MediaRecord {
    pub id: String,
    pub name: String,
    pub kind: MediaKind,
    pub mime: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    pub created_at: String,
    /// The file was cleaned up; the record stays.
    pub deleted: bool,
}

pub struct MediaStore {
    dir: PathBuf,
    limit: u64,
    /// Bytes promised to uploads that are still running, which no `media` row counts yet.
    reserved: Mutex<u64>,
}

/// An upload's share of the storage limit, given back when it ends, however it ends.
struct Reservation<'a> {
    media: &'a MediaStore,
    bytes: u64,
}

/// Bytes an upload of unknown length reserves at a time.
const RESERVE_STEP: u64 = 4 * 1024 * 1024;

impl Reservation<'_> {
    /// Make sure at least `size` bytes are reserved.
    fn cover(&mut self, store: &Store, size: u64) -> Result<()> {
        if size <= self.bytes {
            return Ok(());
        }
        let mut reserved = self.media.reserved.lock().unwrap_or_else(|e| e.into_inner());
        let others = *reserved - self.bytes;
        let used = self.media.used(store)?.saturating_add(others);
        let free = self.media.limit.saturating_sub(used);
        if size > free {
            return Err(self.media.full_error(used, Some(size)));
        }
        let want = size.max(self.bytes.saturating_add(RESERVE_STEP)).min(free);
        *reserved = others + want;
        self.bytes = want;
        Ok(())
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut reserved = self.media.reserved.lock().unwrap_or_else(|e| e.into_inner());
        *reserved = reserved.saturating_sub(self.bytes);
    }
}

/// A temporary file that is deleted when it goes out of use, also when the upload is dropped
/// because the sender went away.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        // Gone already when it was moved to its place.
        let _ = std::fs::remove_file(&self.0);
    }
}

impl MediaStore {
    pub fn new(dir: PathBuf, limit: u64) -> MediaStore {
        MediaStore { dir, limit, reserved: Mutex::new(0) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_of(&self, sha256: &str) -> PathBuf {
        self.dir.join(sha256)
    }

    /// Bytes used by stored files.
    pub fn used(&self, store: &Store) -> Result<u64> {
        store.read(|c| {
            let n: i64 =
                c.query_row("SELECT COALESCE(SUM(size), 0) FROM media WHERE deleted_at IS NULL", [], |r| {
                    r.get(0)
                })?;
            Ok(n as u64)
        })
    }

    fn full_error(&self, used: u64, adding: Option<u64>) -> Error {
        let mb = |b: u64| b / (1024 * 1024);
        let msg = match adding {
            Some(a) => format!(
                "This upload ({} MB) would pass the storage limit of {} MB; {} MB is in use",
                mb(a),
                mb(self.limit),
                mb(used)
            ),
            None => {
                format!("The storage limit of {} MB is reached; {} MB is in use", mb(self.limit), mb(used))
            }
        };
        Error::new(
            ErrorKind::Invalid,
            Problem::new("storage_full", msg).at("file").hint(
                "Delete drafts or cancelled posts that use large files, wait for cleanup of published media, \
                 or raise SENDCAST_STORAGE_LIMIT_MB.",
            ),
        )
    }

    /// Store a stream of bytes. Written to a temporary file chunk by chunk and hashed on the way;
    /// the type comes from the content, not from `name`.
    pub async fn ingest<S, E>(
        &self,
        store: &Store,
        name: &str,
        declared_len: Option<u64>,
        mut body: S,
    ) -> Result<MediaRecord>
    where
        S: Stream<Item = std::result::Result<Bytes, E>> + Unpin,
        E: std::fmt::Display,
    {
        let mut space = Reservation { media: self, bytes: 0 };
        if let Some(len) = declared_len {
            space.cover(store, len)?;
        }
        let tmp_dir = self.dir.join("tmp");
        tokio::fs::create_dir_all(&tmp_dir).await?;
        let tmp = TempFile(tmp_dir.join(crate::new_id("up")));
        let mut file = tokio::fs::File::create(&tmp.0).await?;
        let mut hasher = Sha256::new();
        let mut size: u64 = 0;
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| {
                Error::new(
                    ErrorKind::Invalid,
                    Problem::new("upload_interrupted", format!("The upload stopped: {e}")),
                )
            })?;
            size += chunk.len() as u64;
            space.cover(store, size)?;
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        let sha = hex::encode(hasher.finalize());
        if size == 0 {
            return Err(Error::invalid(vec![Problem::new("empty_file", "The file is empty").at("file")]));
        }
        let probe_path = tmp.0.clone();
        let probe = tokio::task::spawn_blocking(move || probe_file(&probe_path))
            .await
            .map_err(|e| Error::internal(e.to_string()))??;
        let Some(probe) = probe else {
            return Err(Error::invalid(vec![
                Problem::new(
                    "unsupported_file",
                    format!("{name} is neither a supported image, a video nor a PDF document"),
                )
                .at("file")
                .hint(format!("Supported types: {SUPPORTED}.")),
            ]));
        };
        let dest = self.path_of(&sha);
        if !dest.exists() {
            tokio::fs::rename(&tmp.0, &dest).await?;
        }
        let clean_name = clean_name(name, probe.ext);
        let now = crate::now();
        let id = store.write(|tx| {
            let existing: Option<(String, Option<i64>)> = tx
                .query_row("SELECT id, deleted_at FROM media WHERE sha256 = ?1", [&sha], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            if let Some((id, _)) = existing {
                // Same bytes as a stored file: reuse it (and revive it if it was cleaned up).
                tx.execute("UPDATE media SET deleted_at = NULL WHERE id = ?1", [&id])?;
                return Ok(id);
            }
            let id = crate::new_id("med");
            tx.execute(
                "INSERT INTO media (id, sha256, name, kind, mime, size, width, height, duration_ms, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    sha,
                    clean_name,
                    probe.kind().as_str(),
                    probe.mime,
                    size as i64,
                    probe.width,
                    probe.height,
                    probe.duration_ms.map(|d| d as i64),
                    now
                ],
            )?;
            Ok(id)
        })?;
        self.get(store, &id)
    }

    /// Store a local file by streaming it.
    pub async fn ingest_path(&self, store: &Store, path: &Path) -> Result<MediaRecord> {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        let reader = ChunkReader::open(path, 1024 * 1024).await.map_err(|e| {
            Error::invalid(vec![
                Problem::new("file_unreadable", format!("Cannot read {}: {e}", path.display())).at("path"),
            ])
        })?;
        let len = reader.size;
        self.ingest(store, &name, Some(len), Box::pin(reader.into_stream())).await
    }

    /// Store a file from a web address, streaming the download.
    pub async fn ingest_url(&self, store: &Store, http: &reqwest::Client, url: &str) -> Result<MediaRecord> {
        let bad = |m: String| Error::invalid(vec![Problem::new("download_failed", m).at("url")]);
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(bad(format!("'{url}' is not a web address")));
        }
        let resp = http.get(url).send().await.map_err(|e| bad(format!("Cannot download {url}: {e}")))?;
        if !resp.status().is_success() {
            return Err(bad(format!("{url} answered {}", resp.status())));
        }
        let len = resp.content_length();
        let name = url
            .rsplit('/')
            .next()
            .and_then(|s| s.split('?').next())
            .filter(|s| !s.is_empty())
            .unwrap_or("download");
        let name = name.to_string();
        self.ingest(store, &name, len, Box::pin(resp.bytes_stream())).await
    }

    pub fn get(&self, store: &Store, id: &str) -> Result<MediaRecord> {
        store
            .read(|c| Ok(c.query_row(&format!("{SELECT_MEDIA} WHERE id = ?1"), [id], row_to_record).optional()?))?
            .ok_or_else(|| {
                Error::not_found("unknown_media", format!("No media with the id {id}"))
                    .with_hint("List stored media with `sendcast list-media`, or stage a file with `sendcast stage-media`.")
            })
    }

    /// The path and type of a stored, not deleted file.
    pub fn file_of(&self, store: &Store, id: &str) -> Result<Option<(PathBuf, String)>> {
        let row: Option<(String, String, Option<i64>)> = store.read(|c| {
            Ok(c.query_row("SELECT sha256, mime, deleted_at FROM media WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?)
        })?;
        Ok(row.filter(|r| r.2.is_none()).map(|(sha, mime, _)| (self.path_of(&sha), mime)))
    }

    pub fn set_alt(&self, store: &Store, id: &str, alt: Option<&str>) -> Result<MediaRecord> {
        let n =
            store.write(|tx| Ok(tx.execute("UPDATE media SET alt = ?2 WHERE id = ?1", params![id, alt])?))?;
        if n == 0 {
            return self.get(store, id);
        }
        self.get(store, id)
    }

    pub fn list(&self, store: &Store) -> Result<Vec<MediaRecord>> {
        store.read(|c| {
            let mut st = c.prepare(&format!("{SELECT_MEDIA} ORDER BY created_at DESC LIMIT 500"))?;
            let rows = st.query_map([], row_to_record)?.collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Delete files no longer needed. Returns how many were deleted.
    /// - never attached to a post and older than 7 days;
    /// - every target using it is published or cancelled, the last one `retention_days` ago.
    pub fn cleanup(&self, store: &Store, now: i64, retention_days: i64) -> Result<usize> {
        let unattached_before = now - 7 * 86_400;
        let released_before = now - retention_days * 86_400;
        let doomed: Vec<(String, String)> = store.read(|c| {
            let mut st = c.prepare(
                "SELECT m.id, m.sha256 FROM media m
                 WHERE m.deleted_at IS NULL AND (
                   (NOT EXISTS (SELECT 1 FROM post_media pm WHERE pm.media_id = m.id) AND m.created_at < ?1)
                   OR (
                     EXISTS (SELECT 1 FROM post_media pm WHERE pm.media_id = m.id)
                     AND NOT EXISTS (
                       SELECT 1 FROM post_media pm JOIN targets t ON t.post_id = pm.post_id
                       WHERE pm.media_id = m.id AND t.state NOT IN ('published', 'cancelled'))
                     AND (SELECT MAX(t.updated_at) FROM post_media pm JOIN targets t ON t.post_id = pm.post_id
                          WHERE pm.media_id = m.id) < ?2
                   )
                 )",
            )?;
            let rows = st
                .query_map(params![unattached_before, released_before], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(rows)
        })?;
        for (id, sha) in &doomed {
            let _ = std::fs::remove_file(self.path_of(sha));
            store.write(|tx| {
                tx.execute("UPDATE media SET deleted_at = ?2 WHERE id = ?1", params![id, now])?;
                Ok(())
            })?;
        }
        // Leftovers of interrupted uploads.
        if let Ok(rd) = std::fs::read_dir(self.dir.join("tmp")) {
            for e in rd.flatten() {
                let old = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .map(|t| t.elapsed().map(|d| d.as_secs() > 86_400).unwrap_or(false))
                    .unwrap_or(false);
                if old {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        Ok(doomed.len())
    }
}

const SELECT_MEDIA: &str =
    "SELECT id, name, kind, mime, size, width, height, duration_ms, alt, created_at, deleted_at FROM media";

fn row_to_record(r: &rusqlite::Row) -> rusqlite::Result<MediaRecord> {
    let kind: String = r.get(2)?;
    let created: i64 = r.get(9)?;
    let deleted: Option<i64> = r.get(10)?;
    Ok(MediaRecord {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: MediaKind::parse(&kind).unwrap_or(MediaKind::Image),
        mime: r.get(3)?,
        size: r.get::<_, i64>(4)? as u64,
        width: r.get(5)?,
        height: r.get(6)?,
        duration_ms: r.get::<_, Option<i64>>(7)?.map(|d| d as u64),
        alt: r.get(8)?,
        created_at: crate::core::time::to_rfc3339(created),
        deleted: deleted.is_some(),
    })
}

/// The display name an upload called `name` would get for a stored file's type.
pub fn name_for(name: &str, rec: &MediaRecord) -> String {
    clean_name(name, rec.name.rsplit_once('.').map_or("bin", |(_, ext)| ext))
}

/// A safe display name with the extension that matches the real type.
fn clean_name(name: &str, ext: &str) -> String {
    let base = Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let base: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_lowercase();
    let base = if base.is_empty() { "file".to_string() } else { base };
    format!("{base}.{ext}")
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Minimal files with real headers, built in code so the repository carries no binaries.
    pub fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        v
    }

    pub fn sample_jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        // APP0 segment of 16 bytes, to be skipped.
        v.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
        v.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        // SOF0
        v.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        v.extend_from_slice(&[0xFF, 0xD9]);
        v
    }

    pub fn sample_webp_vp8x(w: u32, h: u32) -> Vec<u8> {
        let mut v = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
        v.extend_from_slice(&[10, 0, 0, 0, 0, 0, 0, 0]);
        let (w1, h1) = (w - 1, h - 1);
        v.extend_from_slice(&[w1 as u8, (w1 >> 8) as u8, (w1 >> 16) as u8]);
        v.extend_from_slice(&[h1 as u8, (h1 >> 8) as u8, (h1 >> 16) as u8]);
        v
    }

    fn bx(typ: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend_from_slice(body);
        v
    }

    /// An MP4/MOV with `ftyp`, a large `mdat` first and `moov` at the end (as cameras write it).
    pub fn sample_mp4(brand: &[u8; 4], w: u32, h: u32, secs: u32, mdat_len: usize) -> Vec<u8> {
        let mut ftyp = brand.to_vec();
        ftyp.extend_from_slice(&[0, 0, 2, 0]);
        ftyp.extend_from_slice(b"isommp41");
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&(secs * 1000).to_be_bytes());
        let mut tkhd = vec![0u8; 84];
        tkhd[76..80].copy_from_slice(&(w << 16).to_be_bytes());
        tkhd[80..84].copy_from_slice(&(h << 16).to_be_bytes());
        let trak = bx(b"trak", &bx(b"tkhd", &tkhd));
        let mut moov_body = bx(b"mvhd", &mvhd);
        moov_body.extend_from_slice(&trak);
        let mut v = bx(b"ftyp", &ftyp);
        v.extend_from_slice(&bx(b"mdat", &vec![0u8; mdat_len]));
        v.extend_from_slice(&bx(b"moov", &moov_body));
        v
    }

    fn probe_bytes(bytes: &[u8]) -> Option<Probe> {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, bytes).unwrap();
        probe_file(&p).unwrap()
    }

    #[test]
    fn reads_headers_of_each_type() {
        let p = probe_bytes(&sample_jpeg(1200, 630)).unwrap();
        assert_eq!((p.mime, p.width, p.height), ("image/jpeg", Some(1200), Some(630)));
        let p = probe_bytes(&sample_png(800, 600)).unwrap();
        assert_eq!((p.mime, p.width, p.height), ("image/png", Some(800), Some(600)));
        let p = probe_bytes(&sample_webp_vp8x(1920, 1080)).unwrap();
        assert_eq!((p.mime, p.width, p.height), ("image/webp", Some(1920), Some(1080)));
        let p = probe_bytes(&sample_mp4(b"isom", 1280, 720, 42, 4096)).unwrap();
        assert_eq!(
            (p.mime, p.width, p.height, p.duration_ms),
            ("video/mp4", Some(1280), Some(720), Some(42_000))
        );
        assert_eq!(p.kind(), MediaKind::Video);
        let p = probe_bytes(&sample_mp4(b"qt  ", 1080, 1920, 7, 16)).unwrap();
        assert_eq!(
            (p.mime, p.width, p.height, p.duration_ms),
            ("video/quicktime", Some(1080), Some(1920), Some(7000))
        );
        let p = probe_bytes(b"%PDF-1.7 hello").unwrap();
        assert_eq!((p.mime, p.kind(), p.width), ("application/pdf", MediaKind::Document, None));
        assert!(probe_bytes(b"PDF-1.7 not quite").is_none());
    }

    fn store_in(dir: &Path, limit: u64) -> (Store, MediaStore) {
        (Store::open(&dir.join("sendcast.db")).unwrap(), MediaStore::new(dir.join("media"), limit))
    }

    fn one(
        bytes: Vec<u8>,
    ) -> futures_util::stream::Iter<std::vec::IntoIter<std::result::Result<Bytes, String>>> {
        futures_util::stream::iter(vec![Ok(Bytes::from(bytes))])
    }

    #[tokio::test]
    async fn wrong_extension_is_stored_as_its_real_type() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), u64::MAX);
        let rec = ms.ingest(&store, "photo.png", None, one(sample_jpeg(10, 10))).await.unwrap();
        assert_eq!(rec.mime, "image/jpeg");
        assert_eq!(rec.name, "photo.jpg");
        assert_eq!(rec.kind, MediaKind::Image);
        // Same bytes again: stored once.
        let again = ms.ingest(&store, "other.jpg", None, one(sample_jpeg(10, 10))).await.unwrap();
        assert_eq!(again.id, rec.id);
        assert_eq!(
            std::fs::read_dir(ms.dir()).unwrap().filter(|e| e.as_ref().unwrap().path().is_file()).count(),
            1
        );
    }

    #[tokio::test]
    async fn a_pdf_with_any_name_is_stored_as_a_document() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), u64::MAX);
        let bytes = b"%PDF-1.4\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF\n".to_vec();
        let rec = ms.ingest(&store, "deck.bin", None, one(bytes.clone())).await.unwrap();
        assert_eq!(
            (rec.kind, rec.mime.as_str(), rec.name.as_str()),
            (MediaKind::Document, "application/pdf", "deck.pdf")
        );
        assert_eq!(rec.size, bytes.len() as u64);
        assert_eq!(ms.get(&store, &rec.id).unwrap().kind, MediaKind::Document);
    }

    #[tokio::test]
    async fn unsupported_file_is_rejected_with_the_supported_types() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), u64::MAX);
        let e = ms.ingest(&store, "notes.txt", None, one(b"just text".to_vec())).await.unwrap_err();
        assert_eq!(e.errors[0].code, "unsupported_file");
        assert!(e.errors[0].hint.as_ref().unwrap().contains("MP4"));
        assert!(e.errors[0].hint.as_ref().unwrap().contains("PDF"));
        assert_eq!(ms.list(&store).unwrap().len(), 0);
    }

    /// Files left in the folder of running uploads.
    fn leftovers(ms: &MediaStore) -> usize {
        std::fs::read_dir(ms.dir().join("tmp")).map(|d| d.count()).unwrap_or(0)
    }

    #[tokio::test]
    async fn parallel_uploads_share_the_storage_limit() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), 10_000);
        // Two uploads of unknown length, both under way, 6 KB each: together they pass the limit.
        let upload = |seed: u8| {
            let mut head = sample_png(seed as u32, 1);
            head.resize(3_000, seed);
            let chunks = [head, vec![seed; 3_000]];
            Box::pin(futures_util::stream::iter(chunks).then(|c| async move {
                tokio::task::yield_now().await;
                Ok::<_, String>(Bytes::from(c))
            }))
        };
        let (a, b) = tokio::join!(
            ms.ingest(&store, "a.png", None, upload(1)),
            ms.ingest(&store, "b.png", None, upload(2))
        );
        assert!(a.is_ok() != b.is_ok(), "exactly one fits");
        let refused = a.err().or(b.err()).unwrap();
        assert_eq!(refused.errors[0].code, "storage_full");
        assert_eq!(*ms.reserved.lock().unwrap(), 0, "both gave their share back");
        assert_eq!(leftovers(&ms), 0);
        // What is left can still be used, to the last byte.
        let mut rest = sample_png(9, 9);
        rest.resize(4_000, 0);
        ms.ingest(&store, "c.png", Some(4_000), one(rest)).await.unwrap();
        assert_eq!(ms.used(&store).unwrap(), 10_000);
    }

    #[tokio::test]
    async fn an_abandoned_or_broken_upload_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), u64::MAX);
        // The sender goes silent after the first part, then goes away.
        let stalled = one(sample_png(1, 1)).chain(futures_util::stream::pending());
        let upload = ms.ingest(&store, "a.png", None, stalled);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(200), upload).await.is_err());
        assert_eq!(leftovers(&ms), 0);
        assert_eq!(*ms.reserved.lock().unwrap(), 0);
        // Starts like a JPEG and ends inside its header.
        let e = ms.ingest(&store, "b.jpg", None, one(vec![0xFF, 0xD8, 0xFF, 0xC0, 0])).await.unwrap_err();
        assert_eq!(e.errors[0].code, "unsupported_file");
        assert_eq!(leftovers(&ms), 0);
    }

    #[tokio::test]
    async fn stage_from_path_and_web_address() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), u64::MAX);
        let file = dir.path().join("cover.webp");
        std::fs::write(&file, sample_webp_vp8x(640, 480)).unwrap();
        let rec = ms.ingest_path(&store, &file).await.unwrap();
        assert_eq!(
            (rec.mime.as_str(), rec.width, rec.name.as_str()),
            ("image/webp", Some(640), "cover.webp")
        );

        let site = crate::testing::Standin::start().await;
        site.on("GET", "/clip.mov", |_| {
            crate::testing::Reply::bytes(200, "video/quicktime", sample_mp4(b"qt  ", 720, 1280, 3, 2048))
        });
        let http = reqwest::Client::new();
        let rec = ms.ingest_url(&store, &http, &format!("{}/clip.mov", site.base)).await.unwrap();
        assert_eq!((rec.kind, rec.duration_ms), (MediaKind::Video, Some(3000)));
        let e = ms.ingest_url(&store, &http, &format!("{}/missing.mp4", site.base)).await.unwrap_err();
        assert_eq!(e.errors[0].code, "download_failed");
    }

    #[tokio::test]
    async fn alternative_text_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), u64::MAX);
        let rec = ms.ingest(&store, "a.png", None, one(sample_png(2, 2))).await.unwrap();
        let rec = ms.set_alt(&store, &rec.id, Some("A red square")).unwrap();
        assert_eq!(rec.alt.as_deref(), Some("A red square"));
    }

    #[tokio::test]
    async fn cleanup_rules() {
        use crate::testing::{T0, connect_fake, manual_clock, test_app};
        let (app, _d) = test_app().await;
        let acc = connect_fake(&app, "a").await;
        let stage = |bytes: Vec<u8>| {
            let app = app.clone();
            async move { app.media.ingest(&app.store, "f.png", None, one(bytes)).await.unwrap().id }
        };
        let loose = stage(sample_png(1, 1)).await;
        let published = stage(sample_png(2, 2)).await;
        let scheduled = stage(sample_png(3, 3)).await;
        let post_with = |m: String, at: i64| {
            let app = app.clone();
            let acc = acc.clone();
            async move {
                let input = crate::core::posts::PostInput {
                    text: "x".into(),
                    media: vec![crate::core::validation::MediaRef { id: m, alt: None }],
                    accounts: vec![acc],
                    ..Default::default()
                };
                crate::core::posts::save(&app, None, &input, crate::core::posts::Mode::Schedule(at))
                    .await
                    .unwrap()
                    .post
                    .id
            }
        };
        let p_pub = post_with(published.clone(), T0 + 60).await;
        post_with(scheduled.clone(), T0 + 400 * 86_400).await;
        app.store
            .write(|tx| {
                Ok(tx.execute(
                    "UPDATE targets SET state = 'published', updated_at = ?2 WHERE post_id = ?1",
                    rusqlite::params![p_pub, T0],
                )?)
            })
            .unwrap();

        manual_clock(&app).advance(8 * 86_400);
        assert_eq!(
            app.media.cleanup(&app.store, app.now(), 30).unwrap(),
            1,
            "only the never-attached file goes after 7 days"
        );
        assert!(app.media.get(&app.store, &loose).unwrap().deleted);

        manual_clock(&app).advance(23 * 86_400);
        assert_eq!(app.media.cleanup(&app.store, app.now(), 30).unwrap(), 1);
        let rec = app.media.get(&app.store, &published).unwrap();
        assert!(rec.deleted, "deleted 30 days after publishing");
        assert_eq!((rec.name.as_str(), rec.mime.as_str()), ("f.png", "image/png"), "the record stays");
        assert!(app.media.file_of(&app.store, &published).unwrap().is_none());
        assert!(!app.media.get(&app.store, &scheduled).unwrap().deleted, "still scheduled: kept");
    }

    #[tokio::test]
    async fn storage_full_names_limit_use_and_fix() {
        let dir = tempfile::tempdir().unwrap();
        let (store, ms) = store_in(dir.path(), 3 * 1024 * 1024);
        let first = sample_mp4(b"isom", 1, 1, 1, 2 * 1024 * 1024);
        let first_len = first.len() as u64;
        ms.ingest(&store, "a.mp4", None, one(first)).await.unwrap();
        let e = ms
            .ingest(&store, "b.mp4", None, one(sample_mp4(b"isom", 1, 1, 2, 2 * 1024 * 1024)))
            .await
            .unwrap_err();
        let p = &e.errors[0];
        assert_eq!(p.code, "storage_full");
        assert!(p.message.contains("3 MB") && p.message.contains("in use"), "{}", p.message);
        assert!(p.hint.as_ref().unwrap().contains("SENDCAST_STORAGE_LIMIT_MB"));
        assert_eq!(ms.used(&store).unwrap(), first_len);
    }
}
