//! Pure-Rust show file I/O: format detection, native `.olc` (gzip/JSON),
//! USITT ASCII Light Cue (`IDENT 3:0`), GDTF, MVR, and ETC Eos `.esf3d`/`.esf2`.

pub mod a3d;
pub mod ascii;
pub mod eos_personality;
pub mod eos_spectral;
pub mod eos_wire;
pub mod error;
pub mod esf3d;
pub mod file_type;
pub mod gdtf;
pub mod mvr;
pub mod olc;
pub mod zip_reader;

pub use a3d::{eos_euler_to_olc, parse_working_a3d};
pub use ascii::{
    AsciiDialect, AsciiParseResult, DetectedChaser, convert_chasers_to_effects, decode_ascii_bytes,
    detect_ascii_chasers, match_fixture_in_library, parse_ascii, parse_ascii_level,
    parse_ascii_with_meta, write_ascii,
};
pub use eos_wire::{EosValue, decode_showdat, encode_showdat};
pub use error::FileError;
pub use esf3d::{
    Esf3dArchive, parse_esf3d_bytes, parse_esf3d_bytes_with_library, read_esf3d_file,
    read_esf3d_file_with_library,
};
pub use file_type::{FileType, detect_from_bytes, detect_from_path};
pub use gdtf::{
    GdtfParsed, GdtfWheel, GdtfWheelSlot, map_gdtf_attribute, parse_gdtf_bytes,
    parse_gdtf_full_bytes, parse_gdtf_full_xml, parse_gdtf_xml,
};
pub use mvr::{
    MvrDrapery, MvrFixture, MvrFocusPoint, MvrMesh, MvrScene, MvrTruss, cie_xyy_to_hex,
    classify_mesh_layer_kind, detect_stage_bounds, import_mvr_into_show, matrix_to_pos_ori,
    parse_mvr_bytes, parse_mvr_matrix, parse_mvr_xml,
};
pub use olc::{OlcDocument, read_olc_bytes, read_olc_file, write_olc_bytes, write_olc_file};
pub use zip_reader::ZipArchive;
