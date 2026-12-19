use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::onnx::Error;
use crate::{sam, split};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const RECV_RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
const PER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK_BYTES: usize = 64 * 1024;
const PROGRESS_STEP_BYTES: u64 = 128 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const CANCELLED_MESSAGE: &str = "Download cancelled";

const I_SEE_THROUGH_BASE: &str =
    "https://huggingface.co/Takenoko12345678/i-See-through/resolve/8555cb3be880001cb3c8535cb02bdb3fd1c6dbb0";
const SAM21_TINY_ZIP_URL: &str =
    "https://huggingface.co/vietanhdev/segment-anything-2.1-onnx-models/resolve/6a3ac868340a3196a349050a6efae22a5acc0330/sam2.1_hiera_tiny_20260221.zip";
const SAM21_TINY_ZIP_SHA256: &str = "c602cb3f6fd297312a415f885f0df3f0eef9fbb334b069c9d30e828f2ae7c69a";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelPackage {
    ISeeThrough,
    Sam21Tiny,
}

#[derive(Clone, Copy, Debug)]
pub struct ModelCatalogEntry {
    pub package: ModelPackage,
    pub title: &'static str,
    pub source_repo: &'static str,
    pub source_url: &'static str,
    pub licence_name: &'static str,
    pub licence_summary: &'static str,
    pub approx_size: &'static str,
    pub subfolder: &'static str,
}

#[derive(Clone, Debug)]
pub struct DownloadItem {
    pub name: String,
    pub url: String,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DownloadProgress {
    pub file_name: String,
    pub file_index: usize,
    pub file_count: usize,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

pub struct DownloadStream {
    pub reader: Box<dyn Read>,
    pub total_bytes: Option<u64>,
}

pub trait ModelSource {
    fn open(&self, url: &str) -> Result<DownloadStream, Error>;
}

pub struct HttpsModelSource;

impl ModelSource for HttpsModelSource {
    fn open(&self, url: &str) -> Result<DownloadStream, Error> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RECV_RESPONSE_TIMEOUT))
            .timeout_per_read(Some(PER_READ_TIMEOUT))
            .https_only(true)
            .build()
            .into();
        let response = agent.get(url).call()?;
        let total_bytes = response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());
        Ok(DownloadStream { reader: Box::new(response.into_body().into_reader()), total_bytes })
    }
}

pub fn catalog_entry(package: ModelPackage) -> ModelCatalogEntry {
    match package {
        ModelPackage::ISeeThrough => ModelCatalogEntry {
            package,
            title: "i-See-through v0.1.0",
            source_repo: "Takenoko12345678/i-See-through",
            source_url: "https://huggingface.co/Takenoko12345678/i-See-through",
            licence_name: "Open RAIL++-M / Open RAIL-M",
            licence_summary: "Hosted on Hugging Face by Takenoko12345678. Inherits Open RAIL++-M and Open RAIL-M use restrictions from See-through. Settei saves MODEL_CARD.md, NOTICE and LICENSE in the model folder.",
            approx_size: "~160 MB",
            subfolder: "i-see-through",
        },
        ModelPackage::Sam21Tiny => ModelCatalogEntry {
            package,
            title: "Segment Anything 2.1 Hiera-Tiny",
            source_repo: "vietanhdev/segment-anything-2.1-onnx-models",
            source_url: "https://huggingface.co/vietanhdev/segment-anything-2.1-onnx-models",
            licence_name: "Apache 2.0",
            licence_summary: "Hosted on Hugging Face by vietanhdev. ONNX export of Meta's Segment Anything 2.1 Hiera-Tiny, distributed under the Apache 2.0 licence.",
            approx_size: "~150 MB",
            subfolder: "sam21-tiny",
        },
    }
}

fn i_see_through_items() -> Vec<DownloadItem> {
    let entries: [(&str, Option<&str>); 7] = [
        ("body.onnx", Some("6b6c7c205e12a96a1f5e37daf88420f25ec79ee1db105302bf1afd758aa45dde")),
        ("head.onnx", Some("bc02f7d2f9c4d23ff9963aec390febc75a246a7cae7f34008fa46f97f9fa522f")),
        ("refiner.onnx", Some("f2fb9c1791ded63cf248fab59f8c43a5fe9bd284a582ae215c7386a847c3253a")),
        ("MANIFEST.json", None),
        ("MODEL_CARD.md", None),
        ("NOTICE", None),
        ("LICENSE", None),
    ];
    entries
        .into_iter()
        .map(|(name, sha)| DownloadItem {
            name: name.into(),
            url: format!("{I_SEE_THROUGH_BASE}/{name}"),
            sha256: sha.map(str::to_owned),
        })
        .collect()
}

fn sam21_tiny_zip_item() -> DownloadItem {
    DownloadItem {
        name: "sam2.1_hiera_tiny_20260221.zip".into(),
        url: SAM21_TINY_ZIP_URL.into(),
        sha256: Some(SAM21_TINY_ZIP_SHA256.into()),
    }
}

pub fn download_package(
    package: ModelPackage,
    destination: &Path,
    on_progress: &dyn Fn(DownloadProgress),
    cancelled: &AtomicBool,
) -> Result<(), Error> {
    match package {
        ModelPackage::ISeeThrough => {
            let items = i_see_through_items();
            download_files_with_source(destination, &items, &HttpsModelSource, on_progress, cancelled)?;
            split::find_models(destination)?;
            Ok(())
        }
        ModelPackage::Sam21Tiny => {
            let archive_item = sam21_tiny_zip_item();
            download_zip_models_with_source(destination, &archive_item, &HttpsModelSource, on_progress, cancelled)?;
            sam::find_models(destination)?;
            Ok(())
        }
    }
}

struct DownloadContext<'a> {
    source: &'a dyn ModelSource,
    on_progress: &'a dyn Fn(DownloadProgress),
    cancelled: &'a AtomicBool,
}

#[derive(Clone, Copy)]
struct FileStep {
    file_index: usize,
    file_count: usize,
}

pub fn download_files_with_source(
    destination: &Path,
    items: &[DownloadItem],
    source: &dyn ModelSource,
    on_progress: &dyn Fn(DownloadProgress),
    cancelled: &AtomicBool,
) -> Result<(), Error> {
    std::fs::create_dir_all(destination)?;
    let context = DownloadContext { source, on_progress, cancelled };
    let file_count = items.len();
    for (file_index, item) in items.iter().enumerate() {
        let target = destination.join(&item.name);
        if already_verified(&target, item.sha256.as_deref())? {
            let size = std::fs::metadata(&target).map(|meta| meta.len()).unwrap_or(0);
            on_progress(DownloadProgress {
                file_name: item.name.clone(),
                file_index,
                file_count,
                downloaded_bytes: size,
                total_bytes: Some(size),
            });
            continue;
        }
        let step = FileStep { file_index, file_count };
        stream_verified_file(&target, item, step, &context)?;
    }
    Ok(())
}

pub fn download_zip_models_with_source(
    destination: &Path,
    archive_item: &DownloadItem,
    source: &dyn ModelSource,
    on_progress: &dyn Fn(DownloadProgress),
    cancelled: &AtomicBool,
) -> Result<(), Error> {
    std::fs::create_dir_all(destination)?;
    let context = DownloadContext { source, on_progress, cancelled };
    let archive_path = destination.join(format!(".{}", archive_item.name));
    let step = FileStep { file_index: 0, file_count: 1 };
    let download_result = stream_verified_file(&archive_path, archive_item, step, &context);
    if let Err(error) = download_result {
        let _ = std::fs::remove_file(&archive_path);
        return Err(error);
    }
    let extract_result = extract_onnx_entries(&archive_path, destination, cancelled);
    let _ = std::fs::remove_file(&archive_path);
    extract_result
}

fn stream_verified_file(
    target: &Path,
    item: &DownloadItem,
    step: FileStep,
    context: &DownloadContext<'_>,
) -> Result<(), Error> {
    if context.cancelled.load(Ordering::Relaxed) {
        return Err(CANCELLED_MESSAGE.into());
    }
    let part_path = part_file_path(target)?;
    let _ = std::fs::remove_file(&part_path);
    let mut stream = context.source.open(&item.url)?;
    (context.on_progress)(DownloadProgress {
        file_name: item.name.clone(),
        file_index: step.file_index,
        file_count: step.file_count,
        downloaded_bytes: 0,
        total_bytes: stream.total_bytes,
    });
    let write_result = (|| -> Result<String, Error> {
        let mut output = File::create(&part_path)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; CHUNK_BYTES];
        let mut downloaded = 0u64;
        let mut reported = 0u64;
        loop {
            if context.cancelled.load(Ordering::Relaxed) {
                return Err(CANCELLED_MESSAGE.into());
            }
            let read_count = stream.reader.read(&mut buffer)?;
            if read_count == 0 {
                break;
            }
            let chunk = &buffer[..read_count];
            output.write_all(chunk)?;
            hasher.update(chunk);
            downloaded += read_count as u64;
            if downloaded - reported >= PROGRESS_STEP_BYTES {
                reported = downloaded;
                (context.on_progress)(DownloadProgress {
                    file_name: item.name.clone(),
                    file_index: step.file_index,
                    file_count: step.file_count,
                    downloaded_bytes: downloaded,
                    total_bytes: stream.total_bytes,
                });
            }
        }
        output.flush()?;
        (context.on_progress)(DownloadProgress {
            file_name: item.name.clone(),
            file_index: step.file_index,
            file_count: step.file_count,
            downloaded_bytes: downloaded,
            total_bytes: stream.total_bytes.or(Some(downloaded)),
        });
        Ok(hex_digest(&hasher.finalize()))
    })();
    let actual_sha = match write_result {
        Ok(digest) => digest,
        Err(error) => {
            let _ = std::fs::remove_file(&part_path);
            return Err(error);
        }
    };
    if let Some(expected_sha) = &item.sha256
        && !actual_sha.eq_ignore_ascii_case(expected_sha)
    {
        let _ = std::fs::remove_file(&part_path);
        return Err(format!("{} failed checksum check (expected {}, got {})", item.name, expected_sha, actual_sha).into());
    }
    if let Err(error) = std::fs::rename(&part_path, target) {
        let _ = std::fs::remove_file(&part_path);
        return Err(error.into());
    }
    Ok(())
}

fn extract_onnx_entries(archive_path: &Path, destination: &Path, cancelled: &AtomicBool) -> Result<(), Error> {
    let mut archive = ZipArchive::new(File::open(archive_path)?)?;
    let mut selected = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry.name()?.into_owned();
        if entry_name.contains('\\')
            || !Path::new(&entry_name).components().all(|component| matches!(component, Component::Normal(_)))
        {
            return Err(format!("model archive has an unsafe path: {entry_name}").into());
        }
        let Some(file_name) = Path::new(&entry_name).file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if file_name.to_ascii_lowercase().ends_with(".onnx") {
            selected.push((index, file_name.to_owned()));
        }
    }
    if selected.is_empty() {
        return Err("the downloaded archive contained no .onnx files".into());
    }
    let mut staged: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::with_capacity(selected.len());
    let mut total_written = 0u64;
    let mut buffer = vec![0u8; CHUNK_BYTES];
    let stage_result = (|| -> Result<(), Error> {
        for (index, file_name) in selected {
            if cancelled.load(Ordering::Relaxed) {
                return Err(CANCELLED_MESSAGE.into());
            }
            let target = destination.join(&file_name);
            let part = part_file_path(&target)?;
            staged.push((part.clone(), target));
            let mut entry = archive.by_index(index)?;
            let mut output = File::create(&part)?;
            loop {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(CANCELLED_MESSAGE.into());
                }
                let read_count = entry.read(&mut buffer)?;
                if read_count == 0 {
                    break;
                }
                total_written = total_written
                    .checked_add(read_count as u64)
                    .ok_or("extracted model exceeds size limit")?;
                if total_written > MAX_EXTRACTED_BYTES {
                    return Err("extracted model exceeds size limit".into());
                }
                output.write_all(&buffer[..read_count])?;
            }
            output.flush()?;
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err(CANCELLED_MESSAGE.into());
        }
        Ok(())
    })();
    if let Err(error) = stage_result {
        for (part, _) in &staged {
            let _ = std::fs::remove_file(part);
        }
        return Err(error);
    }
    for (part, target) in &staged {
        if let Err(error) = std::fs::rename(part, target) {
            for (remaining_part, _) in &staged {
                let _ = std::fs::remove_file(remaining_part);
            }
            return Err(error.into());
        }
    }
    Ok(())
}

fn already_verified(path: &Path, expected_sha: Option<&str>) -> Result<bool, Error> {
    if !path.is_file() {
        return Ok(false);
    }
    let Some(expected) = expected_sha else {
        return Ok(true);
    };
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_BYTES];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex_digest(&hasher.finalize()).eq_ignore_ascii_case(expected))
}

fn part_file_path(target: &Path) -> Result<std::path::PathBuf, Error> {
    let file_name = target.file_name().ok_or("download target has no file name")?;
    let mut part_name = std::ffi::OsString::from(".");
    part_name.push(file_name);
    part_name.push(".part");
    Ok(target.with_file_name(part_name))
}

fn hex_digest(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
