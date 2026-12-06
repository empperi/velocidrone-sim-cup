//! Offline protocol inspection, JSON shape fingerprinting, and Markdown reporting.

pub mod report;
pub mod shape;

pub use report::{
    InspectionAccumulator, InspectionReport, JsonShapeSummary, MarkerEntry, finalize_inspection,
    fold_record_into_stats, format_elapsed_mm_ss_mmm, inspect_capture_file, inspect_capture_reader,
    render_markdown_report,
};
pub use shape::fingerprint_json_shape;
