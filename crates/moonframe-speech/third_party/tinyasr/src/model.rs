//! Zipformer2 (icefall, causal) encoder, stateless RNN-T decoder and joiner.
//!
//! Activations are row-major `t x channels`. One set of weights runs both ways:
//! - full context (`Model::full`): the second pass over a finished segment, no attention mask, each depthwise
//!   convolution sees the whole segment;
//! - streaming (`Stream`): 32-frame chunks at 50 Hz (64 feature frames, 640 ms) with 128 frames of left context,
//!   carrying the attention keys/values, the nonlinear-attention input and the convolution tails between chunks,
//!   as icefall's `streaming_forward` and the sherpa-onnx export do.

use alloc::borrow::Cow;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[cfg(not(feature = "std"))]
use crate::compat::F32Ext;
use crate::fbank::{BINS, Fbank};
use crate::pool::{copy, give, zeros};
use crate::kernels::{Linear, Packed, Quant, QuantF, Weight, exp, gemm_attn_qk, gemm_attn_wv, ln, sigmoid, tanh};

// ---------------------------------------------------------------------------------------------- weights

// Moonframe: the rest of this file, cut between items, in the same module.
include!("model/tensors.rs");
include!("model/layers.rs");
include!("model/heads.rs");
include!("model/run.rs");
include!("model/decode.rs");
include!("model/stream.rs");
include!("model/tests.rs");
