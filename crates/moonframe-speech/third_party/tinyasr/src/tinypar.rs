//! tinypar: ~790 KB int4-g64 all-languages paragraph & line-break model (0 = space, 1 = \n, 2 = \n\n).
//! Pure Rust, zero dependencies, no_std + alloc compatible, zero unsafe.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

#[cfg(not(feature = "std"))]
use crate::compat::F32Ext;
use crate::kernels::{self, Packed};
use crate::Word;

const NUM_BUCKETS: usize = 8192;
const EMB_DIM: usize = 64;
const LANG_EMB_DIM: usize = 16;
const N_SCALARS: usize = 15;
const IN_DIM: usize = EMB_DIM * 3 + N_SCALARS + LANG_EMB_DIM; // 223
const D_MODEL: usize = 160;
const N_HEADS: usize = 4;
const HEAD_DIM: usize = D_MODEL / N_HEADS; // 40
const FFN_DIM: usize = 320;
const N_LAYERS: usize = 4;
const MAX_POS: usize = 64;
/// Minimum total transcript length (in Unicode chars) before inserting line / paragraph breaks.
pub(crate) const MIN_PARA_CHARS: usize = 300;
/// Minimum sentences and chars in the current paragraph before allowing a new \n\n break.
const MIN_BLOCK_SENTS: usize = 2;
const MIN_BLOCK_CHARS: usize = 180;
/// Precision-balanced \n\n threshold (avoids the 2x over-splitting of raw max-F1 tau=0.34).
const BALANCED_TAU_PP: f32 = 0.50;

// Moonframe: the rest of this file, cut between items, in the same module.
include!("tinypar/net.rs");
include!("tinypar/text.rs");
include!("tinypar/tests.rs");
