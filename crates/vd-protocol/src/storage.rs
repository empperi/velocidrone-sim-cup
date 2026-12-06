//! Immediate-flush `.jsonl` writer and crash-resilient streaming reader.

use std::io::{BufRead, BufReader};
use std::path::Path;

use tokio::fs::File;
use tokio::io::{AsyncWrite, AsyncWriteExt, BufWriter};
use vd_types::time::{Clock, UnixMicros};

use crate::envelope::{CaptureEvent, CaptureRecord, build_record, validate_record_version};
use crate::error::ProtocolError;

/// Async `.jsonl` writer that samples `C` (`Clock`) and flushes every record immediately.
#[derive(Debug)]
pub struct CaptureWriter<W, C> {
    writer: W,
    clock: C,
    session_start: UnixMicros,
    next_seq: u64,
}

impl<W, C> CaptureWriter<W, C>
where
    W: AsyncWrite + Unpin,
    C: Clock,
{
    /// Creates a [`CaptureWriter`] whose `session_start` is sampled from `clock.now()`.
    pub fn new(writer: W, clock: C) -> Self {
        let session_start = clock.now();
        Self::with_session_start(writer, clock, session_start)
    }

    /// Creates a [`CaptureWriter`] with an explicit `session_start` timestamp.
    pub const fn with_session_start(writer: W, clock: C, session_start: UnixMicros) -> Self {
        Self {
            writer,
            clock,
            session_start,
            next_seq: 0,
        }
    }

    /// Samples `clock.now()`, writes one JSON line terminated by `\n`, and flushes immediately.
    pub async fn write_event(
        &mut self,
        event: CaptureEvent,
    ) -> Result<CaptureRecord, ProtocolError> {
        let now = self.clock.now();
        let record = build_record(self.next_seq, self.session_start, now, event);
        let mut serialized = serde_json::to_string(&record)?;
        serialized.push('\n');
        self.writer.write_all(serialized.as_bytes()).await?;
        self.writer.flush().await?;
        self.next_seq = self.next_seq.saturating_add(1);
        Ok(record)
    }

    /// Returns the session start timestamp used to compute `elapsed_us`.
    pub const fn session_start(&self) -> UnixMicros {
        self.session_start
    }

    /// Returns the next sequence number that will be assigned.
    pub const fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Returns a shared reference to the underlying clock.
    pub const fn clock(&self) -> &C {
        &self.clock
    }

    /// Consumes the writer and returns the underlying sink.
    pub fn into_inner(self) -> W {
        self.writer
    }
}

impl<C: Clock> CaptureWriter<BufWriter<File>, C> {
    /// Creates a capture file at `path`, creating missing parent directories if needed.
    pub async fn create_file(path: &Path, clock: C) -> Result<Self, ProtocolError> {
        ensure_parent_dir(path).await?;
        let file = File::create(path).await?;
        Ok(Self::new(BufWriter::new(file), clock))
    }

    /// Flushes buffered data and syncs file contents and metadata to disk.
    pub async fn sync_file(&mut self) -> Result<(), ProtocolError> {
        self.writer.flush().await?;
        self.writer.get_ref().sync_all().await?;
        Ok(())
    }
}

async fn ensure_parent_dir(path: &Path) -> Result<(), ProtocolError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if !parent.as_os_str().is_empty() {
        tokio::fs::create_dir_all(parent).await?;
    }
    Ok(())
}

/// Outcome yielded by [`CaptureReader`] for each non-empty line in a `.jsonl` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureReadItem {
    /// Valid, schema-compatible [`CaptureRecord`].
    Record(CaptureRecord),
    /// Crash-interrupted trailing line that lacked a valid JSON closing token at EOF.
    TruncatedTrailingLine {
        /// 1-based line number of the truncated trailing line.
        line: usize,
        /// Raw line text with trailing newline characters stripped.
        raw: String,
    },
}

/// Streaming `.jsonl` reader that tracks 1-based line numbers and tolerates truncated final lines.
#[derive(Debug)]
pub struct CaptureReader<R> {
    reader: R,
    line_number: usize,
    pending_line: Option<(usize, String)>,
    exhausted: bool,
}

impl<R: BufRead> CaptureReader<R> {
    /// Wraps a buffered reader in a [`CaptureReader`].
    pub const fn new(reader: R) -> Self {
        Self {
            reader,
            line_number: 0,
            pending_line: None,
            exhausted: false,
        }
    }

    fn read_next_non_empty_line(&mut self) -> Result<Option<(usize, String)>, ProtocolError> {
        if let Some(pending) = self.pending_line.take() {
            return Ok(Some(pending));
        }
        let mut buf = String::new();
        let mut bytes_read = self.reader.read_line(&mut buf)?;
        while bytes_read > 0 && buf.trim().is_empty() {
            self.line_number = self.line_number.saturating_add(1);
            buf.clear();
            bytes_read = self.reader.read_line(&mut buf)?;
        }
        if bytes_read == 0 {
            return Ok(None);
        }
        self.line_number = self.line_number.saturating_add(1);
        let cleaned = buf.trim_end_matches(['\r', '\n']).to_owned();
        Ok(Some((self.line_number, cleaned)))
    }

    fn parse_line_item(
        &mut self,
        line: usize,
        raw: String,
    ) -> Result<CaptureReadItem, ProtocolError> {
        match serde_json::from_str::<CaptureRecord>(raw.trim()) {
            Ok(record) => validate_record_version(record).map(CaptureReadItem::Record),
            Err(source) => self.classify_parse_error(line, raw, source),
        }
    }

    fn classify_parse_error(
        &mut self,
        line: usize,
        raw: String,
        source: serde_json::Error,
    ) -> Result<CaptureReadItem, ProtocolError> {
        if !source.is_eof() {
            return Err(ProtocolError::ParseLine { line, source });
        }
        if let Some(next_line) = self.read_next_non_empty_line()? {
            // Preserve peeked line so the error clearly belongs to the mid-file line.
            self.pending_line = Some(next_line);
            Err(ProtocolError::ParseLine { line, source })
        } else {
            self.exhausted = true;
            Ok(CaptureReadItem::TruncatedTrailingLine { line, raw })
        }
    }
}

impl CaptureReader<BufReader<std::fs::File>> {
    /// Opens an existing `.jsonl` capture file for streaming iteration.
    pub fn open_file(path: &Path) -> Result<Self, ProtocolError> {
        let file = std::fs::File::open(path)?;
        Ok(Self::new(BufReader::new(file)))
    }
}

impl<R: BufRead> Iterator for CaptureReader<R> {
    type Item = Result<CaptureReadItem, ProtocolError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.exhausted {
            return None;
        }
        match self.read_next_non_empty_line() {
            Ok(Some((line, raw))) => Some(self.parse_line_item(line, raw)),
            Ok(None) => {
                self.exhausted = true;
                None
            }
            Err(err) => {
                self.exhausted = true;
                Some(Err(err))
            }
        }
    }
}
