//! Pure-Rust show file I/O: format detection, native `.olc` (gzip/JSON),
//! and USITT ASCII Light Cue (`IDENT 3:0`) parsing and export.

pub mod ascii;
pub mod error;
pub mod file_type;
pub mod olc;

pub use ascii::{parse_ascii, parse_ascii_level, write_ascii};
pub use error::FileError;
pub use file_type::{FileType, detect_from_bytes, detect_from_path};
pub use olc::{OlcDocument, read_olc_bytes, read_olc_file, write_olc_bytes, write_olc_file};
