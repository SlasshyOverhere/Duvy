//! Android placeholder: the unrar C++ build does not compile under the NDK,
//! so RAR archives are refused here; ZIP/7z/tar keep working.
#![allow(dead_code)]

use super::{ArchiveAnalysis, DriveReader, IndexedEntry};
use crate::cloud::drive;
use std::io::Write;

pub(crate) const RAR_EXTRACT_METHOD: u16 = 0xFFFF;
pub(crate) const MAX_RAR_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub(crate) const MAX_EXTRACTED_BYTES: u64 = super::entry::MAX_ENTRY_SIZE_BYTES;
pub(crate) const MULTI_VOLUME_MESSAGE: &str = "Multi-volume RAR is not supported yet.";

const UNSUPPORTED: &str = "RAR archives aren't supported on Android yet";

pub(crate) async fn analyze(
    _reader: &DriveReader<'_>,
    _file: &drive::DriveFile,
    _password: Option<&str>,
) -> Result<ArchiveAnalysis, String> {
    Err(UNSUPPORTED.into())
}

pub(crate) async fn extract_entry(
    _reader: &DriveReader<'_>,
    _entry: &IndexedEntry,
    _password: Option<&str>,
    _out: &mut (dyn Write + Send),
) -> Result<(), String> {
    Err(UNSUPPORTED.into())
}
