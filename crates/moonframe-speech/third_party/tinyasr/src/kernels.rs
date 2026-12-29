//! Matrix kernels. Float: the micro-kernel is explicit NEON on aarch64; elsewhere it is written so LLVM
//! auto-vectorizes it (SIMD128 on wasm, SSE on x86-64). Integer weights (`Quant`): see below.

use alloc::vec;
use alloc::vec::Vec;

#[cfg(not(feature = "std"))]
use crate::compat::F32Ext;

// Micro-kernel tile: MR rows x NR columns of accumulators. aarch64 has 32 vector registers
// (4x16 = 16 accumulators); wasm SIMD / x86-64 SSE have 16 (2x16 = 8).
const NR: usize = 16; // output columns per panel
#[cfg(all(target_arch = "arm", any(target_os = "android", target_os = "linux")))]
const MR: usize = 2; // output rows per micro-kernel call (16 q registers: 2x16 = 8 accumulators)
#[cfg(target_arch = "aarch64")]
const MR: usize = 5; // output rows per micro-kernel call (5x4 = 20 acc + 5 a + 4 b = 29 <= 32 q registers, zero spills)
#[cfg(target_arch = "wasm32")]
const MR: usize = 3; // output rows per micro-kernel call (3x4 = 12 acc + 4 panel <= 16 registers on x86/arm64 V8)
#[cfg(not(any(target_arch = "aarch64", target_arch = "wasm32", all(target_arch = "arm", any(target_os = "android", target_os = "linux")))))]
const MR: usize = 6; // output rows per micro-kernel call
const MB: usize = 64; // rows per cache block
/// Rows up to which x86-64 multiplies integer weights widened in registers (more: widened once per cache block).
#[cfg(target_arch = "x86_64")]
const SMALL: usize = 16;

// Moonframe: the rest of this file, cut between items, in the same module.
include!("kernels/float.rs");
include!("kernels/math.rs");
include!("kernels/quant.rs");
include!("kernels/pack.rs");
include!("kernels/neon.rs");
include!("kernels/arm.rs");
include!("kernels/wasm.rs");
include!("kernels/linear.rs");
include!("kernels/x86.rs");
include!("kernels/tests.rs");
