#[cfg(all(target_arch = "arm", any(target_os = "android", target_os = "linux")))]
#[allow(unsafe_code, clippy::needless_range_loop)]
mod neon_arm {
    /// ARMv7 NEON: same widening multiply-accumulate as aarch64 `neon::plain` (vmull.s8 + vmlal.s8 + vpadal.s16),
    /// one output pair at a time so RP <= 2 row pairs hold at most 8 int32x4 accumulators in the 16 q registers.
    #[inline(never)]
    pub unsafe fn plain<const RP: usize, const INT4: bool>(a: *const i8, sa: *const f32, w: *const u8, sw: *const f32, k: usize, g: usize, t: &mut [[[f32; 4]; 4]; super::RPMAX]) {
        const { assert!(RP == 1 || RP == 2) };
        let ng = k / g;
        let steps = g / 16;
        // SAFETY: as `neon::plain`; ARMv7 NEON is enabled.
        unsafe {
            let mut accf = [[[0f32; 4]; 4]; RP];
            for pp in 0..4 {
                for c in 0..ng {
                    let mut sums = [[0i32; 4]; RP];
                    let wp0 = w.add(c * g * if INT4 { 4 } else { 8 } + 16 * pp);
                    let ap0_init = a.add(c * g * 2);
                    let stride_w: usize = 64;
                    if RP == 2 {
                        let s0 = sums[0].as_mut_ptr();
                        let s1 = sums[1].as_mut_ptr();
                        if INT4 {
                            core::arch::asm!(
                                "vmov.i32 q0, #0",
                                "vmov.i32 q1, #0",
                                "vmov.i32 q2, #0",
                                "vmov.i32 q3, #0",
                                "vmov.i32 q4, #0",
                                "vmov.i32 q5, #0",
                                "vmov.i32 q6, #0",
                                "vmov.i32 q7, #0",
                                "vmov.i8 q12, #0xf0",
                                "2:",
                                "pld [{wp}, #128]",
                                "vld1.8 {{d18, d19}}, [{wp}], {sw}",
                                "vld1.8 {{d20, d21, d22, d23}}, [{ap0}]!",
                                "vshl.i8 q8, q9, #4",
                                "vand q9, q9, q12",
                                "vmull.s8 q13, d20, d16",
                                "vmull.s8 q14, d20, d17",
                                "vmull.s8 q15, d21, d16",
                                "vmlal.s8 q13, d22, d18",
                                "vmlal.s8 q14, d22, d19",
                                "vmlal.s8 q15, d23, d18",
                                "vpadal.s16 q0, q13",
                                "vmull.s8 q13, d21, d17",
                                "vpadal.s16 q1, q14",
                                "vmlal.s8 q13, d23, d19",
                                "vpadal.s16 q2, q15",
                                "vld1.8 {{d20, d21, d22, d23}}, [{ap1}]!",
                                "vpadal.s16 q3, q13",
                                "vmull.s8 q13, d20, d16",
                                "vmull.s8 q14, d20, d17",
                                "vmull.s8 q15, d21, d16",
                                "vmlal.s8 q13, d22, d18",
                                "vmlal.s8 q14, d22, d19",
                                "vmlal.s8 q15, d23, d18",
                                "vpadal.s16 q4, q13",
                                "vmull.s8 q13, d21, d17",
                                "vpadal.s16 q5, q14",
                                "vmlal.s8 q13, d23, d19",
                                "vpadal.s16 q6, q15",
                                "subs {rem}, {rem}, #1",
                                "vpadal.s16 q7, q13",
                                "bne 2b",
                                "vpadd.i32 d0, d0, d1",
                                "vpadd.i32 d2, d2, d3",
                                "vpadd.i32 d0, d0, d2",
                                "vpadd.i32 d4, d4, d5",
                                "vpadd.i32 d6, d6, d7",
                                "vpadd.i32 d1, d4, d6",
                                "vst1.32 {{d0, d1}}, [{s0}]",
                                "vpadd.i32 d8, d8, d9",
                                "vpadd.i32 d10, d10, d11",
                                "vpadd.i32 d8, d8, d10",
                                "vpadd.i32 d12, d12, d13",
                                "vpadd.i32 d14, d14, d15",
                                "vpadd.i32 d9, d12, d14",
                                "vst1.32 {{d8, d9}}, [{s1}]",
                                wp = inout(reg) wp0 => _,
                                sw = in(reg) stride_w,
                                ap0 = inout(reg) ap0_init => _,
                                ap1 = inout(reg) ap0_init.add(2 * k) => _,
                                rem = inout(reg) steps => _,
                                s0 = in(reg) s0,
                                s1 = in(reg) s1,
                                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                                out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                                out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                                options(nostack),
                            );
                        } else {
                            core::arch::asm!(
                                "vmov.i32 q0, #0",
                                "vmov.i32 q1, #0",
                                "vmov.i32 q2, #0",
                                "vmov.i32 q3, #0",
                                "vmov.i32 q4, #0",
                                "vmov.i32 q5, #0",
                                "vmov.i32 q6, #0",
                                "vmov.i32 q7, #0",
                                "2:",
                                "pld [{wp}, #128]",
                                "vld1.8 {{d16, d17}}, [{wp}], {sw}",
                                "vld1.8 {{d18, d19}}, [{wp}], {sw}",
                                "vld1.8 {{d20, d21, d22, d23}}, [{ap0}]!",
                                "vmull.s8 q13, d20, d16",
                                "vmull.s8 q14, d20, d17",
                                "vmull.s8 q15, d21, d16",
                                "vmlal.s8 q13, d22, d18",
                                "vmlal.s8 q14, d22, d19",
                                "vmlal.s8 q15, d23, d18",
                                "vpadal.s16 q0, q13",
                                "vmull.s8 q13, d21, d17",
                                "vpadal.s16 q1, q14",
                                "vmlal.s8 q13, d23, d19",
                                "vpadal.s16 q2, q15",
                                "vld1.8 {{d20, d21, d22, d23}}, [{ap1}]!",
                                "vpadal.s16 q3, q13",
                                "vmull.s8 q13, d20, d16",
                                "vmull.s8 q14, d20, d17",
                                "vmull.s8 q15, d21, d16",
                                "vmlal.s8 q13, d22, d18",
                                "vmlal.s8 q14, d22, d19",
                                "vmlal.s8 q15, d23, d18",
                                "vpadal.s16 q4, q13",
                                "vmull.s8 q13, d21, d17",
                                "vpadal.s16 q5, q14",
                                "vmlal.s8 q13, d23, d19",
                                "vpadal.s16 q6, q15",
                                "subs {rem}, {rem}, #1",
                                "vpadal.s16 q7, q13",
                                "bne 2b",
                                "vpadd.i32 d0, d0, d1",
                                "vpadd.i32 d2, d2, d3",
                                "vpadd.i32 d0, d0, d2",
                                "vpadd.i32 d4, d4, d5",
                                "vpadd.i32 d6, d6, d7",
                                "vpadd.i32 d1, d4, d6",
                                "vst1.32 {{d0, d1}}, [{s0}]",
                                "vpadd.i32 d8, d8, d9",
                                "vpadd.i32 d10, d10, d11",
                                "vpadd.i32 d8, d8, d10",
                                "vpadd.i32 d12, d12, d13",
                                "vpadd.i32 d14, d14, d15",
                                "vpadd.i32 d9, d12, d14",
                                "vst1.32 {{d8, d9}}, [{s1}]",
                                wp = inout(reg) wp0 => _,
                                sw = in(reg) stride_w,
                                ap0 = inout(reg) ap0_init => _,
                                ap1 = inout(reg) ap0_init.add(2 * k) => _,
                                rem = inout(reg) steps => _,
                                s0 = in(reg) s0,
                                s1 = in(reg) s1,
                                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                                out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                                out("q13") _, out("q14") _, out("q15") _,
                                options(nostack),
                            );
                        }
                    } else {
                        let s0 = sums[0].as_mut_ptr();
                        if INT4 {
                            core::arch::asm!(
                                "vmov.i32 q0, #0",
                                "vmov.i32 q1, #0",
                                "vmov.i32 q2, #0",
                                "vmov.i32 q3, #0",
                                "vmov.i8 q12, #0xf0",
                                "2:",
                                "pld [{wp}, #128]",
                                "vld1.8 {{d18, d19}}, [{wp}], {sw}",
                                "vld1.8 {{d20, d21, d22, d23}}, [{ap0}]!",
                                "vshl.i8 q8, q9, #4",
                                "vand q9, q9, q12",
                                "vmull.s8 q13, d20, d16",
                                "vmull.s8 q14, d20, d17",
                                "vmull.s8 q15, d21, d16",
                                "vmlal.s8 q13, d22, d18",
                                "vmlal.s8 q14, d22, d19",
                                "vmlal.s8 q15, d23, d18",
                                "vpadal.s16 q0, q13",
                                "vmull.s8 q13, d21, d17",
                                "vpadal.s16 q1, q14",
                                "vmlal.s8 q13, d23, d19",
                                "vpadal.s16 q2, q15",
                                "subs {rem}, {rem}, #1",
                                "vpadal.s16 q3, q13",
                                "bne 2b",
                                "vpadd.i32 d0, d0, d1",
                                "vpadd.i32 d2, d2, d3",
                                "vpadd.i32 d0, d0, d2",
                                "vpadd.i32 d4, d4, d5",
                                "vpadd.i32 d6, d6, d7",
                                "vpadd.i32 d1, d4, d6",
                                "vst1.32 {{d0, d1}}, [{s0}]",
                                wp = inout(reg) wp0 => _,
                                sw = in(reg) stride_w,
                                ap0 = inout(reg) ap0_init => _,
                                rem = inout(reg) steps => _,
                                s0 = in(reg) s0,
                                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                                out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                                options(nostack),
                            );
                        } else {
                            core::arch::asm!(
                                "vmov.i32 q0, #0",
                                "vmov.i32 q1, #0",
                                "vmov.i32 q2, #0",
                                "vmov.i32 q3, #0",
                                "2:",
                                "pld [{wp}, #128]",
                                "vld1.8 {{d16, d17}}, [{wp}], {sw}",
                                "vld1.8 {{d18, d19}}, [{wp}], {sw}",
                                "vld1.8 {{d20, d21, d22, d23}}, [{ap0}]!",
                                "vmull.s8 q13, d20, d16",
                                "vmull.s8 q14, d20, d17",
                                "vmull.s8 q15, d21, d16",
                                "vmlal.s8 q13, d22, d18",
                                "vmlal.s8 q14, d22, d19",
                                "vmlal.s8 q15, d23, d18",
                                "vpadal.s16 q0, q13",
                                "vmull.s8 q13, d21, d17",
                                "vpadal.s16 q1, q14",
                                "vmlal.s8 q13, d23, d19",
                                "vpadal.s16 q2, q15",
                                "subs {rem}, {rem}, #1",
                                "vpadal.s16 q3, q13",
                                "bne 2b",
                                "vpadd.i32 d0, d0, d1",
                                "vpadd.i32 d2, d2, d3",
                                "vpadd.i32 d0, d0, d2",
                                "vpadd.i32 d4, d4, d5",
                                "vpadd.i32 d6, d6, d7",
                                "vpadd.i32 d1, d4, d6",
                                "vst1.32 {{d0, d1}}, [{s0}]",
                                wp = inout(reg) wp0 => _,
                                sw = in(reg) stride_w,
                                ap0 = inout(reg) ap0_init => _,
                                rem = inout(reg) steps => _,
                                s0 = in(reg) s0,
                                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                                out("q13") _, out("q14") _, out("q15") _,
                                options(nostack),
                            );
                        }
                    }
                    let sw0 = *sw.add(c * 8 + 2 * pp);
                    let sw1 = *sw.add(c * 8 + 2 * pp + 1);
                    for r in 0..RP {
                        let sap = sa.add((r * ng + c) * 4);
                        accf[r][pp][0] += sums[r][0] as f32 * (*sap * sw0);
                        accf[r][pp][1] += sums[r][1] as f32 * (*sap.add(1) * sw1);
                        accf[r][pp][2] += sums[r][2] as f32 * (*sap.add(2) * sw0);
                        accf[r][pp][3] += sums[r][3] as f32 * (*sap.add(3) * sw1);
                    }
                }
            }
            for r in 0..RP {
                t[r] = accf[r];
            }
        }
    }
}
