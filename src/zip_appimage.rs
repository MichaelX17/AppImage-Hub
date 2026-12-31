//! Inspection and safe extraction of `.AppImage` binaries packaged inside `.zip` archives.
//!
//! Supports both local `.zip` files and remote GitHub release `.zip` assets (via
//! bounded HTTP `Range` requests against the ZIP Central Directory, avoiding full
//! downloads of archives that do not contain an AppImage).

use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

/// Maximum ZIP tail slice needed to locate the End of Central Directory record
/// (22-byte EOCD header + up to 65,535-byte archive comment).
const ZIP_TAIL_PROBE_BYTES: u64 = 65_557;

/// Safety cap for remote Central Directory fetches (4 MiB).
const MAX_REMOTE_CD_BYTES: u64 = 4 * 1024 * 1024;

/// Timeout for probing a remote `.zip` asset's Central Directory.
const REMOTE_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Result of inspecting the tail bytes of a ZIP archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipProbeResult {
    /// Central directory was fully present in the tail; bool indicates whether
    /// an AppImage entry was found.
    Found(bool),
    /// The Central Directory lies before the fetched tail and requires one
    /// additional bounded range read.
    NeedRange { offset: u64, len: u64 },
    /// Not a valid ZIP archive or unsupported layout.
    Invalid,
}

/// True when `path` starts with a standard ZIP local-file-header magic (`PK\x03\x04`).
pub fn is_zip_file(path: &Path) -> bool {
    let mut header = [0_u8; 4];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && &header == b"PK\x03\x04"
}

/// Returns the safe file basename if `entry_name` is a valid AppImage entry inside a ZIP.
pub(crate) fn valid_appimage_entry_basename(entry_name: &str) -> Option<&str> {
    if entry_name.is_empty() || entry_name.ends_with('/') || entry_name.ends_with('\\') {
        return None;
    }
    if entry_name.starts_with('/') || entry_name.starts_with('\\') {
        return None;
    }
    let mut last_segment = "";
    for segment in entry_name.split(['/', '\\']) {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        if segment.eq_ignore_ascii_case("__MACOSX") {
            return None;
        }
        last_segment = segment;
    }
    if last_segment.starts_with("._") {
        return None;
    }
    crate::github::is_valid_appimage_asset(last_segment).then_some(last_segment)
}

/// Returns `true` when the local `.zip` archive at `path` contains at least one
/// valid `.AppImage` entry.
pub fn zip_contains_appimage(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    let found = archive
        .file_names()
        .any(|name| valid_appimage_entry_basename(name).is_some());
    found
}

/// Extracts the best-matching `.AppImage` binary from `zip_path` into `dest_path`.
///
/// Enforces zip-slip path safety, [`crate::downloader::MAX_DOWNLOAD_BYTES`]
/// uncompressed size cap, `O_NOFOLLOW` temp creation, `sync_all`, and ELF header
/// verification. Removes `dest_path` on any failure.
pub fn extract_appimage_from_zip(zip_path: &Path, dest_path: &Path) -> Result<String> {
    extract_appimage_from_zip_with_sha256(zip_path, dest_path).map(|(name, _)| name)
}

/// Same as [`extract_appimage_from_zip`], also returning the extracted AppImage's
/// lowercase hex SHA-256 computed incrementally during extraction.
pub(crate) fn extract_appimage_from_zip_with_sha256(
    zip_path: &Path,
    dest_path: &Path,
) -> Result<(String, String)> {
    let file = std::fs::File::open(zip_path)
        .with_context(|| format!("failed to open zip archive {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("failed to read zip archive {}", zip_path.display()))?;

    let arch = std::env::consts::ARCH;
    let mut best: Option<(usize, i32, String)> = None;

    for idx in 0..archive.len() {
        let entry = archive.by_index_raw(idx)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let Some(basename) = valid_appimage_entry_basename(&name) else {
            continue;
        };
        let score = crate::github::score_asset(basename, arch);
        if best
            .as_ref()
            .map(|(_, best_score, _)| score > *best_score)
            .unwrap_or(true)
        {
            best = Some((idx, score, name));
        }
    }

    let (entry_idx, _, entry_name) =
        best.ok_or_else(|| anyhow!("zip archive does not contain an AppImage"))?;

    let mut entry = archive.by_index(entry_idx)?;
    let max_bytes = crate::downloader::MAX_DOWNLOAD_BYTES;
    if entry.size() > max_bytes {
        bail!(
            "extracted AppImage '{entry_name}' is too large ({} bytes; limit {max_bytes} bytes)",
            entry.size()
        );
    }

    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }

    let extract_result = (|| -> Result<String> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.custom_flags(libc::O_NOFOLLOW);
        }
        let raw_out = opts
            .open(dest_path)
            .with_context(|| format!("failed to create {}", dest_path.display()))?;
        let mut out = std::io::BufWriter::with_capacity(64 * 1024, raw_out);

        let mut limited = (&mut entry).take(max_bytes.saturating_add(1));
        let mut buf = [0_u8; 64 * 1024];
        let mut hasher = ring::digest::Context::new(&ring::digest::SHA256);
        let mut header = [0_u8; 4];
        let mut header_len = 0_usize;
        let mut total_written: u64 = 0;
        loop {
            let n = limited
                .read(&mut buf)
                .with_context(|| format!("failed decompressing '{entry_name}'"))?;
            if n == 0 {
                break;
            }
            if header_len < 4 {
                let take = (4 - header_len).min(n);
                header[header_len..header_len + take].copy_from_slice(&buf[..take]);
                header_len += take;
            }
            total_written = total_written
                .checked_add(n as u64)
                .ok_or_else(|| anyhow!("extracted AppImage size overflow"))?;
            if total_written > max_bytes {
                bail!("extracted AppImage '{entry_name}' exceeded the {max_bytes} byte limit");
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])
                .with_context(|| format!("failed writing {}", dest_path.display()))?;
        }
        if header_len < 4 || &header != b"\x7fELF" {
            bail!("extracted entry '{entry_name}' is not a valid AppImage");
        }
        out.flush()
            .with_context(|| format!("failed flushing {}", dest_path.display()))?;
        let raw_out = out
            .into_inner()
            .map_err(|e| anyhow!("failed flushing {}: {}", dest_path.display(), e.error()))?;
        raw_out
            .sync_all()
            .with_context(|| format!("failed syncing {}", dest_path.display()))?;
        drop(raw_out);

        let digest = hasher.finish();
        let mut hex = String::with_capacity(digest.as_ref().len() * 2);
        for byte in digest.as_ref() {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        Ok(hex)
    })();

    if extract_result.is_err() {
        let _ = std::fs::remove_file(dest_path);
    }
    let sha256 = extract_result?;
    Ok((entry_name, sha256))
}

fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64_le(buf: &[u8], offset: usize) -> Option<u64> {
    let bytes: [u8; 8] = buf.get(offset..offset + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

/// Inspects a raw ZIP Central Directory byte slice and returns `true` if any
/// entry is a valid `.AppImage`.
pub fn central_dir_slice_has_appimage(cd: &[u8]) -> bool {
    let mut cursor = 0usize;
    while cursor + 46 <= cd.len() {
        if read_u32_le(cd, cursor) != Some(0x0201_4b50) {
            break;
        }
        let Some(name_len) = read_u16_le(cd, cursor + 28).map(usize::from) else {
            break;
        };
        let Some(extra_len) = read_u16_le(cd, cursor + 30).map(usize::from) else {
            break;
        };
        let Some(comment_len) = read_u16_le(cd, cursor + 32).map(usize::from) else {
            break;
        };

        let Some(name_start) = cursor.checked_add(46) else {
            break;
        };
        let Some(name_end) = name_start.checked_add(name_len) else {
            break;
        };
        let Some(name_bytes) = cd.get(name_start..name_end) else {
            break;
        };

        let name = String::from_utf8_lossy(name_bytes);
        if valid_appimage_entry_basename(&name).is_some() {
            return true;
        }

        let Some(next) = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
        else {
            break;
        };
        cursor = next;
    }
    false
}

/// Parses the End of Central Directory (and ZIP64 EOCD when present) from the
/// tail of a ZIP file fetched starting at `tail_start_offset`.
pub fn probe_zip_tail(tail: &[u8], tail_start_offset: u64) -> ZipProbeResult {
    if tail.len() < 22 {
        return ZipProbeResult::Invalid;
    }

    // Locate EOCD record (PK\x05\x06) scanning from the end of `tail`.
    let mut eocd_pos = None;
    let max_start = tail.len() - 22;
    for pos in (0..=max_start).rev() {
        if read_u32_le(tail, pos) == Some(0x0605_4b50) {
            if let Some(comment_len) = read_u16_le(tail, pos + 20).map(usize::from) {
                if pos + 22 + comment_len == tail.len() {
                    eocd_pos = Some(pos);
                    break;
                }
            }
        }
    }

    let Some(eocd_pos) = eocd_pos else {
        return ZipProbeResult::Invalid;
    };

    let Some(cd_size_32) = read_u32_le(tail, eocd_pos + 12) else {
        return ZipProbeResult::Invalid;
    };
    let Some(cd_offset_32) = read_u32_le(tail, eocd_pos + 16) else {
        return ZipProbeResult::Invalid;
    };

    let (cd_offset, cd_size) = if cd_offset_32 == u32::MAX || cd_size_32 == u32::MAX {
        // ZIP64 End of Central Directory Locator sits 20 bytes before EOCD.
        if eocd_pos < 20 || read_u32_le(tail, eocd_pos - 20) != Some(0x0706_4b50) {
            return ZipProbeResult::Invalid;
        }
        let Some(zip64_eocd_abs) = read_u64_le(tail, eocd_pos - 12) else {
            return ZipProbeResult::Invalid;
        };
        if zip64_eocd_abs < tail_start_offset {
            return ZipProbeResult::Invalid;
        }
        let Ok(rel) = usize::try_from(zip64_eocd_abs - tail_start_offset) else {
            return ZipProbeResult::Invalid;
        };
        if read_u32_le(tail, rel) != Some(0x0606_4b50) {
            return ZipProbeResult::Invalid;
        }
        let Some(size64) = read_u64_le(tail, rel + 40) else {
            return ZipProbeResult::Invalid;
        };
        let Some(off64) = read_u64_le(tail, rel + 48) else {
            return ZipProbeResult::Invalid;
        };
        (off64, size64)
    } else {
        (u64::from(cd_offset_32), u64::from(cd_size_32))
    };

    if cd_size == 0 {
        return ZipProbeResult::Found(false);
    }

    if cd_offset >= tail_start_offset {
        let rel_start = cd_offset - tail_start_offset;
        if let Some(rel_end) = rel_start.checked_add(cd_size) {
            if rel_end <= tail.len() as u64 {
                if let (Ok(s), Ok(e)) = (usize::try_from(rel_start), usize::try_from(rel_end)) {
                    return ZipProbeResult::Found(central_dir_slice_has_appimage(&tail[s..e]));
                }
            }
        }
    }

    if cd_size <= MAX_REMOTE_CD_BYTES {
        ZipProbeResult::NeedRange {
            offset: cd_offset,
            len: cd_size,
        }
    } else {
        ZipProbeResult::Invalid
    }
}

/// Parses `Content-Range: bytes <start>-<end>/<total>` and returns `<start>`.
fn parse_content_range_start(header: &str) -> Option<u64> {
    let rest = header.trim().strip_prefix("bytes ")?;
    let range_part = rest.split('/').next()?;
    let start_str = range_part.split('-').next()?;
    start_str.trim().parse::<u64>().ok()
}

/// Probes a remote `.zip` URL via HTTP `Range` requests to check whether its
/// ZIP Central Directory contains a valid `.AppImage` entry without downloading
/// the entire archive.
pub async fn remote_zip_contains_appimage(
    client: &reqwest::Client,
    url: &str,
    asset_size: u64,
) -> bool {
    let (range_header, requested_start) = if asset_size > 0 {
        let start = asset_size.saturating_sub(ZIP_TAIL_PROBE_BYTES);
        let end = asset_size - 1;
        (format!("bytes={start}-{end}"), Some(start))
    } else {
        (format!("bytes=-{ZIP_TAIL_PROBE_BYTES}"), None)
    };

    let Ok(resp) = client
        .get(url)
        .timeout(REMOTE_PROBE_TIMEOUT)
        .header(reqwest::header::RANGE, range_header)
        .send()
        .await
    else {
        return false;
    };

    let status = resp.status();
    let tail_start = if status == reqwest::StatusCode::PARTIAL_CONTENT {
        resp.headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_start)
            .or(requested_start)
            .unwrap_or(0)
    } else if status == reqwest::StatusCode::OK {
        // Server ignored Range: only read body when it is small enough to stay bounded.
        if resp
            .content_length()
            .map(|len| len > MAX_REMOTE_CD_BYTES)
            .unwrap_or(true)
        {
            return false;
        }
        0
    } else {
        return false;
    };

    let Some(tail_bytes) = read_bounded_bytes(resp, MAX_REMOTE_CD_BYTES as usize).await else {
        return false;
    };

    match probe_zip_tail(&tail_bytes, tail_start) {
        ZipProbeResult::Found(has_appimage) => has_appimage,
        ZipProbeResult::NeedRange { offset, len } if len > 0 && len <= MAX_REMOTE_CD_BYTES => {
            let end = offset.saturating_add(len).saturating_sub(1);
            let Ok(cd_resp) = client
                .get(url)
                .timeout(REMOTE_PROBE_TIMEOUT)
                .header(reqwest::header::RANGE, format!("bytes={offset}-{end}"))
                .send()
                .await
            else {
                return false;
            };
            if cd_resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                return false;
            }
            let Some(cd_bytes) = read_bounded_bytes(cd_resp, MAX_REMOTE_CD_BYTES as usize).await
            else {
                return false;
            };
            central_dir_slice_has_appimage(&cd_bytes)
        }
        _ => false,
    }
}

async fn read_bounded_bytes(resp: reqwest::Response, max_bytes: usize) -> Option<Vec<u8>> {
    use futures_util::StreamExt as _;
    let content_len = resp.content_length();
    if content_len.is_some_and(|len| len > max_bytes as u64) {
        return None;
    }
    let cap = content_len
        .map(|len| (len as usize).min(max_bytes))
        .unwrap_or(0);
    let mut stream = resp.bytes_stream();
    let mut out = Vec::with_capacity(cap);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.ok()?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        out.extend_from_slice(&chunk);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            for (name, data) in entries {
                writer.start_file(*name, opts).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn valid_entry_names_reject_traversal_and_macosx() {
        assert_eq!(
            valid_appimage_entry_basename("melonDS-x86_64.AppImage"),
            Some("melonDS-x86_64.AppImage")
        );
        assert_eq!(
            valid_appimage_entry_basename("nested/melonDS.appimage"),
            Some("melonDS.appimage")
        );
        assert_eq!(
            valid_appimage_entry_basename("__MACOSX/._melonDS.AppImage"),
            None
        );
        assert_eq!(valid_appimage_entry_basename("../evil.AppImage"), None);
        assert_eq!(valid_appimage_entry_basename("/abs.AppImage"), None);
        assert_eq!(valid_appimage_entry_basename("melonDS.exe"), None);
        assert_eq!(
            valid_appimage_entry_basename("melonDS.AppImage.sha256"),
            None
        );
    }

    #[test]
    fn probe_zip_tail_detects_appimage_presence_and_absence() {
        let with_appimage = build_zip_bytes(&[
            ("README.txt", b"hello"),
            ("melonDS-1.0-x86_64.AppImage", b"\x7fELFpayload"),
        ]);
        assert_eq!(
            probe_zip_tail(&with_appimage, 0),
            ZipProbeResult::Found(true)
        );

        let without_appimage = build_zip_bytes(&[("melonDS", b"\x7fELFplain-binary")]);
        assert_eq!(
            probe_zip_tail(&without_appimage, 0),
            ZipProbeResult::Found(false)
        );
    }

    #[test]
    fn extract_appimage_from_zip_extracts_best_elf_entry() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("appimage-hub-zip-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;

        let zip_path = dir.join("melonDS-appimage-x86_64.zip");
        let elf_bytes = b"\x7fELF\x02\x01\x01\x00fake-appimage-payload";
        let zip_bytes = build_zip_bytes(&[
            ("README.md", b"docs"),
            ("melonDS-x86_64.AppImage", elf_bytes),
        ]);
        std::fs::write(&zip_path, &zip_bytes)?;

        assert!(is_zip_file(&zip_path));
        assert!(zip_contains_appimage(&zip_path));

        let dest = dir.join("melonDS.appimage");
        let extracted_name = extract_appimage_from_zip(&zip_path, &dest)?;
        assert_eq!(extracted_name, "melonDS-x86_64.AppImage");
        assert_eq!(std::fs::read(&dest)?, elf_bytes);

        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn extract_appimage_from_zip_rejects_non_elf_payload() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("appimage-hub-zip-nonelf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;

        let zip_path = dir.join("fake.zip");
        let zip_bytes = build_zip_bytes(&[("fake.AppImage", b"not-an-elf-file")]);
        std::fs::write(&zip_path, &zip_bytes)?;

        let dest = dir.join("fake.appimage");
        assert!(extract_appimage_from_zip(&zip_path, &dest).is_err());
        assert!(!dest.exists(), "failed extraction must remove partial dest");

        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn remote_zip_probe_verifies_appimage_over_http_range() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        async fn serve_zip(bytes: Vec<u8>) -> std::net::SocketAddr {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut req = [0_u8; 2048];
                    let _ = sock.read(&mut req).await;
                    let total = bytes.len();
                    let header = format!(
                        "HTTP/1.1 206 Partial Content\r\n\
                         Content-Range: bytes 0-{}/{total}\r\n\
                         Content-Length: {total}\r\n\
                         Connection: close\r\n\r\n",
                        total.saturating_sub(1)
                    );
                    let _ = sock.write_all(header.as_bytes()).await;
                    let _ = sock.write_all(&bytes).await;
                }
            });
            addr
        }

        let client = reqwest::Client::new();

        let with_ai = build_zip_bytes(&[("melonDS-1.0-x86_64.AppImage", b"\x7fELFdata")]);
        let addr_yes = serve_zip(with_ai.clone()).await;
        assert!(
            remote_zip_contains_appimage(
                &client,
                &format!("http://{addr_yes}/melonDS-appimage-x86_64.zip"),
                with_ai.len() as u64,
            )
            .await
        );

        let without_ai = build_zip_bytes(&[("melonDS.bin", b"\x7fELFdata")]);
        let addr_no = serve_zip(without_ai.clone()).await;
        assert!(
            !remote_zip_contains_appimage(
                &client,
                &format!("http://{addr_no}/melonDS-linux-x86_64.zip"),
                without_ai.len() as u64,
            )
            .await
        );

        Ok(())
    }
}
