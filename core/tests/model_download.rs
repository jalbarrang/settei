#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use settei_core::download::{
    DownloadItem, DownloadProgress, DownloadStream, ModelSource, download_files_with_source,
    download_zip_models_with_source,
};
use settei_core::onnx::Error;
use settei_core::sam;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn temporary_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "settei-download-test-{}-{:?}-{name}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

struct MemorySource {
    files: HashMap<String, Vec<u8>>,
    open_count: AtomicUsize,
}

impl ModelSource for MemorySource {
    fn open(&self, url: &str) -> Result<DownloadStream, Error> {
        self.open_count.fetch_add(1, Ordering::Relaxed);
        let bytes = self.files.get(url).ok_or_else(|| format!("missing mock url {url}"))?.clone();
        let total = bytes.len() as u64;
        Ok(DownloadStream { reader: Box::new(Cursor::new(bytes)), total_bytes: Some(total) })
    }
}

fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(&mut cursor);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, bytes) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    cursor.into_inner()
}

#[test]
fn downloads_and_verifies_files_and_skips_already_verified_on_retry() {
    let dir = temporary_dir("files");
    let body_bytes = b"fake-onnx-body-weights".to_vec();
    let licence_bytes = b"Open RAIL++-M".to_vec();
    let source = MemorySource {
        files: HashMap::from([
            ("https://example.test/body.onnx".into(), body_bytes.clone()),
            ("https://example.test/LICENSE".into(), licence_bytes.clone()),
        ]),
        open_count: AtomicUsize::new(0),
    };
    let items = vec![
        DownloadItem {
            name: "body.onnx".into(),
            url: "https://example.test/body.onnx".into(),
            sha256: Some(sha256_hex(&body_bytes)),
        },
        DownloadItem {
            name: "LICENSE".into(),
            url: "https://example.test/LICENSE".into(),
            sha256: None,
        },
    ];
    let cancelled = AtomicBool::new(false);
    let progress_events = AtomicUsize::new(0);
    let on_progress = |_: DownloadProgress| {
        progress_events.fetch_add(1, Ordering::Relaxed);
    };
    download_files_with_source(&dir, &items, &source, &on_progress, &cancelled).unwrap();
    assert_eq!(std::fs::read(dir.join("body.onnx")).unwrap(), body_bytes);
    assert_eq!(std::fs::read(dir.join("LICENSE")).unwrap(), licence_bytes);
    assert!(!dir.join(".body.onnx.part").exists());
    assert_eq!(source.open_count.load(Ordering::Relaxed), 2);
    assert!(progress_events.load(Ordering::Relaxed) >= 2);

    download_files_with_source(&dir, &items, &source, &on_progress, &cancelled).unwrap();
    assert_eq!(source.open_count.load(Ordering::Relaxed), 2, "verified files are not re-downloaded");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rejects_checksum_mismatch_without_leaving_corrupt_file() {
    let dir = temporary_dir("bad-sha");
    let source = MemorySource {
        files: HashMap::from([("https://example.test/head.onnx".into(), b"corrupted".to_vec())]),
        open_count: AtomicUsize::new(0),
    };
    let items = vec![DownloadItem {
        name: "head.onnx".into(),
        url: "https://example.test/head.onnx".into(),
        sha256: Some("0000000000000000000000000000000000000000000000000000000000000000".into()),
    }];
    let cancelled = AtomicBool::new(false);
    let error = download_files_with_source(&dir, &items, &source, &|_| {}, &cancelled)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("checksum"), "{error}");
    assert!(!dir.join("head.onnx").exists());
    assert!(!dir.join(".head.onnx.part").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn extracts_onnx_files_from_verified_zip_and_rejects_unsafe_paths() {
    let dir = temporary_dir("zip-ok");
    let zip_bytes = build_zip(&[
        ("sam2.1_hiera_tiny/sam2.1_hiera_tiny.encoder.onnx", b"enc"),
        ("sam2.1_hiera_tiny/sam2.1_hiera_tiny.decoder.onnx", b"dec"),
        ("sam2.1_hiera_tiny/README.md", b"docs"),
    ]);
    let source = MemorySource {
        files: HashMap::from([("https://example.test/sam.zip".into(), zip_bytes.clone())]),
        open_count: AtomicUsize::new(0),
    };
    let archive_item = DownloadItem {
        name: "sam.zip".into(),
        url: "https://example.test/sam.zip".into(),
        sha256: Some(sha256_hex(&zip_bytes)),
    };
    let cancelled = AtomicBool::new(false);
    download_zip_models_with_source(&dir, &archive_item, &source, &|_| {}, &cancelled).unwrap();
    let found = sam::find_models(&dir).unwrap();
    assert_eq!(std::fs::read(&found.encoder).unwrap(), b"enc");
    assert_eq!(std::fs::read(&found.decoder).unwrap(), b"dec");
    assert!(!dir.join("README.md").exists());
    assert!(!dir.join(".sam.zip").exists());
    std::fs::remove_dir_all(&dir).unwrap();

    let unsafe_dir = temporary_dir("zip-unsafe");
    let unsafe_zip = build_zip(&[
        ("good.encoder.onnx", b"should-not-be-written"),
        ("../escape.onnx", b"bad"),
    ]);
    let unsafe_source = MemorySource {
        files: HashMap::from([("https://example.test/bad.zip".into(), unsafe_zip.clone())]),
        open_count: AtomicUsize::new(0),
    };
    let bad_item = DownloadItem {
        name: "bad.zip".into(),
        url: "https://example.test/bad.zip".into(),
        sha256: Some(sha256_hex(&unsafe_zip)),
    };
    let error = download_zip_models_with_source(&unsafe_dir, &bad_item, &unsafe_source, &|_| {}, &cancelled)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("unsafe path"), "{error}");
    assert!(!unsafe_dir.join("good.encoder.onnx").exists(), "unsafe zip leaves no partial files behind");
    std::fs::remove_dir_all(&unsafe_dir).unwrap();
}

struct CancellingReader {
    cancelled: Arc<AtomicBool>,
    reads: usize,
}

impl Read for CancellingReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reads += 1;
        if self.reads == 1 {
            let chunk = b"first-chunk";
            buf[..chunk.len()].copy_from_slice(chunk);
            self.cancelled.store(true, Ordering::Relaxed);
            return Ok(chunk.len());
        }
        Ok(0)
    }
}

struct CancellingSource {
    cancelled: Arc<AtomicBool>,
}

impl ModelSource for CancellingSource {
    fn open(&self, _: &str) -> Result<DownloadStream, Error> {
        Ok(DownloadStream {
            reader: Box::new(CancellingReader { cancelled: Arc::clone(&self.cancelled), reads: 0 }),
            total_bytes: Some(1024),
        })
    }
}

#[test]
fn cancellation_stops_mid_stream_and_cleans_up_part_file() {
    let dir = temporary_dir("cancel");
    let cancelled = Arc::new(AtomicBool::new(false));
    let source = CancellingSource { cancelled: Arc::clone(&cancelled) };
    let items = vec![DownloadItem {
        name: "refiner.onnx".into(),
        url: "https://example.test/refiner.onnx".into(),
        sha256: None,
    }];
    let error = download_files_with_source(&dir, &items, &source, &|_| {}, &cancelled)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cancelled"), "{error}");
    assert!(!dir.join("refiner.onnx").exists());
    assert!(!dir.join(".refiner.onnx.part").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
