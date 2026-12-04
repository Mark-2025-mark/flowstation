//! Cross-radio codeplug conversion via a universal channel list.
//!
//! Pipeline: upload (CHIRP CSV / UV-5R .img / generic CSV) → filter (band / analog-only)
//! → export (CHIRP CSV, UV-5R image, Motorola-style CPS CSV, DM9100-style CPS CSV).
//!
//! Native proprietary binaries (Motorola CPS `.hex`/`.eeh`, Hongkaide DM9100 CPS) are
//! **not** fully reverse-engineered here: we export CPS-friendly channel CSVs you import
//! in the vendor tool. Bring a sample export later to tighten column maps.

pub mod convert;
pub mod limits;
pub mod model;

pub use convert::{
    ConvertRequest, ConvertResult, convert, list_formats, parse_source, write_export,
};
pub use limits::{RadioLimits, TargetRadio, all_profiles};
pub use model::{BandFilter, ModeFilter, SourceFormat, TargetFormat, UniversalChannel};
