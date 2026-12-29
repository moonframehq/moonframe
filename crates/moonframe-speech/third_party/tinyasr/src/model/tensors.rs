enum Source<'a> {
    Bytes(&'a [u8]),
    #[cfg(feature = "std")]
    File(std::fs::File),
}

impl<'a> Source<'a> {
    fn read_slice(&mut self, off: u64, len: usize) -> R<Cow<'a, [u8]>> {
        match self {
            Source::Bytes(b) => {
                let s = off as usize;
                let e = s.checked_add(len).ok_or(TRUNCATED)?;
                Ok(Cow::Borrowed(b.get(s..e).ok_or(TRUNCATED)?))
            }
            #[cfg(feature = "std")]
            Source::File(f) => {
                use std::io::{Read, Seek, SeekFrom};
                f.seek(SeekFrom::Start(off)).map_err(|_| TRUNCATED)?;
                let mut buf = vec![0u8; len];
                f.read_exact(&mut buf).map_err(|_| TRUNCATED)?;
                Ok(Cow::Owned(buf))
            }
        }
    }
}

enum TensorMeta {
    F32 {
        off: u64,
        len: usize,
    },
    Int {
        bits: u8,
        group: usize,
        row: usize,
        raw_off: u64,
        raw_len: usize,
        scale_off: u64,
        scale_len: usize,
        st: u8,
    },
}

pub struct Tensors<'a> {
    pub(crate) cfg: BTreeMap<String, i32>,
    pub(crate) text: BTreeMap<String, String>, // TZF3: text settings (language codes and rules)
    t: BTreeMap<String, (Vec<usize>, TensorMeta)>,
    src: Source<'a>,
    pub pieces: Vec<String>,
}

/// A tensor as stored: f32 values, or integer codes with one scale per `group` weights of a row (TZF2).
pub(crate) enum Data<'a> {
    F32(Vec<f32>),
    Int(Ints<'a>),
}

/// Integer codes, still as in the file (read where needed, never unpacked whole).
pub(crate) struct Ints<'a> {
    pub(crate) bits: u8,
    pub(crate) group: usize,
    pub(crate) row: usize, // padded row length (multiple of group)
    scale: Vec<f32>,
    raw: Cow<'a, [u8]>, // rows x row codes: int8, or int4 offset by 8, two per byte (low nibble first)
}

impl Ints<'_> {
    /// Code (r, c): int8, or int4 in -8..=7.
    #[inline(always)]
    pub(crate) fn code(&self, r: usize, c: usize) -> i8 {
        let i = r * self.row + c;
        if self.bits == 8 {
            self.raw[i] as i8
        } else {
            let b = self.raw[i / 2];
            (if i % 2 == 0 { b & 15 } else { b >> 4 }) as i8 - 8
        }
    }

    /// Scale of (r, c).
    #[inline(always)]
    pub(crate) fn scale(&self, r: usize, c: usize) -> f32 {
        self.scale[r * (self.row / self.group) + c / self.group]
    }

    /// Code (r, c) times its scale: the f32 weight.
    #[inline(always)]
    fn value(&self, r: usize, c: usize) -> f32 {
        self.code(r, c) as f32 * self.scale(r, c)
    }

    /// Whether every row has one scale (rows of k values, no padding): kept as int8 rows (`QuantF`, `Emb`).
    pub(crate) fn per_row(&self, k: usize) -> bool {
        self.bits == 8 && self.row == k && self.group == k
    }
}

impl Data<'_> {
    /// f32 values (rows x k, padding dropped).
    pub(crate) fn f32(self, dims: &[usize]) -> Vec<f32> {
        match self {
            Data::F32(v) => v,
            Data::Int(q) => {
                let n = dims[0];
                let k: usize = dims[1..].iter().product();
                let mut out = Vec::with_capacity(n * k);
                for r in 0..n {
                    for c in 0..k {
                        out.push(q.value(r, c));
                    }
                }
                out
            }
        }
    }
}

fn f16(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, ((h >> 10) & 0x1f) as u32, (h & 0x3ff) as u32);
    let bits = if e == 0 {
        if m == 0 {
            s << 31
        } else {
            // subnormal: normalize
            let mut e = 127 - 15 + 1;
            let mut m = m;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            (s << 31) | (e << 23) | ((m & 0x3ff) << 13)
        }
    } else if e == 31 {
        (s << 31) | (0xff << 23) | (m << 13)
    } else {
        (s << 31) | ((e + 127 - 15) << 23) | (m << 13)
    };
    f32::from_bits(bits)
}

pub(crate) type R<T> = Result<T, &'static str>;

const TRUNCATED: &str = "model file: truncated";
const BAD: &str = "model file: corrupted tensor header";
const MISSING: &str = "model file: a tensor is missing (corrupted or wrong version?)";
pub(crate) const SHAPE: &str = "model file: a tensor has an unexpected shape (corrupted or wrong version?)";
const SETTING: &str = "model file: a setting is missing or out of range (corrupted or wrong version?)";

enum Cursor<'a> {
    Bytes(&'a [u8], usize),
    #[cfg(feature = "std")]
    File(std::io::BufReader<std::fs::File>, u64, u64),
}

impl<'a> Cursor<'a> {
    fn pos(&self) -> u64 {
        match self {
            Cursor::Bytes(_, p) => *p as u64,
            #[cfg(feature = "std")]
            Cursor::File(_, p, _) => *p,
        }
    }
    fn read_exact(&mut self, dst: &mut [u8]) -> R<()> {
        match self {
            Cursor::Bytes(b, p) => {
                let end = p.checked_add(dst.len()).ok_or(TRUNCATED)?;
                dst.copy_from_slice(b.get(*p..end).ok_or(TRUNCATED)?);
                *p = end;
                Ok(())
            }
            #[cfg(feature = "std")]
            Cursor::File(r, p, len) => {
                use std::io::Read;
                let end = p.checked_add(dst.len() as u64).ok_or(TRUNCATED)?;
                if end > *len {
                    return Err(TRUNCATED);
                }
                r.read_exact(dst).map_err(|_| TRUNCATED)?;
                *p = end;
                Ok(())
            }
        }
    }
    fn skip(&mut self, n: usize) -> R<u64> {
        let start = self.pos();
        match self {
            Cursor::Bytes(b, p) => {
                let end = p.checked_add(n).ok_or(TRUNCATED)?;
                if end > b.len() {
                    return Err(TRUNCATED);
                }
                *p = end;
            }
            #[cfg(feature = "std")]
            Cursor::File(r, p, len) => {
                let end = p.checked_add(n as u64).ok_or(TRUNCATED)?;
                if end > *len {
                    return Err(TRUNCATED);
                }
                r.seek_relative(n as i64).map_err(|_| TRUNCATED)?;
                *p = end;
            }
        }
        Ok(start)
    }
    fn align4(&mut self) -> R<()> {
        let pad = ((4 - (self.pos() % 4)) % 4) as usize;
        if pad != 0 {
            let _ = self.skip(pad)?;
        }
        Ok(())
    }
    fn u8(&mut self) -> R<u8> {
        let mut b = [0u8; 1];
        self.read_exact(&mut b)?;
        Ok(b[0])
    }
    fn u16(&mut self) -> R<usize> {
        let mut b = [0u8; 2];
        self.read_exact(&mut b)?;
        Ok(u16::from_le_bytes(b) as usize)
    }
    fn u32(&mut self) -> R<usize> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b) as usize)
    }
    fn i32(&mut self) -> R<i32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(i32::from_le_bytes(b))
    }
    fn str(&mut self) -> R<String> {
        let n = self.u16()?;
        let mut buf = vec![0u8; n];
        self.read_exact(&mut buf)?;
        String::from_utf8(buf).map_err(|_| "model file: bad utf-8")
    }
    fn into_source(self) -> Source<'a> {
        match self {
            Cursor::Bytes(b, _) => Source::Bytes(b),
            #[cfg(feature = "std")]
            Cursor::File(r, _, _) => Source::File(r.into_inner()),
        }
    }
}

impl<'a> Tensors<'a> {
    /// The `.tzf` file written by `export_tzf.py` (TZF1: f32) or `export_tzf2.py` (TZF2: integer weights; TZF3: as
    /// TZF2 plus text settings after the integer ones). Every size is checked against the file, so a corrupted file is
    /// an error here, never a crash.
    #[cold]
    pub fn parse(b: &'a [u8]) -> R<Tensors<'a>> {
        Self::parse_cursor(Cursor::Bytes(b, 0))
    }

    #[cfg(feature = "std")]
    #[cold]
    pub fn parse_file(file: std::fs::File) -> R<Tensors<'static>> {
        let len = file.metadata().map_err(|_| "model file: cannot stat")?.len();
        Tensors::parse_cursor(Cursor::File(std::io::BufReader::with_capacity(64 * 1024, file), 0, len))
    }

    #[cold]
    fn parse_cursor(mut r: Cursor<'a>) -> R<Tensors<'a>> {
        let mut magic = [0u8; 4];
        r.read_exact(&mut magic)?;
        let (v2, v3) = match &magic {
            b"TZF1" => (false, false),
            b"TZF2" => (true, false),
            // TZF4 (tinyasr 4): TZF3 + lang_dec (a version 3 library refuses it); TZF5 (tinyasr 5): may set
            // "first_block_all" = 0, which a version 4 library would ignore and decode wrongly, so it refuses TZF5;
            // TZF6 (tinyasr 6): the writing rules "lang.K.units" / "lang.K.ends" / "lang.K.trim" (Chinese: one unit per
            // character, 。？！ end a sentence), which a version 5 library would ignore (a sentence as one word);
            // TZF7 (tinyasr 7): optional VAD speech thresholds "vad_on" / "vad_off" (e.g. Arabic: ultra-soft 0.10 / 0.06),
            // which a version 6 library would ignore
            b"TZF3" | b"TZF4" | b"TZF5" | b"TZF6" | b"TZF7" => (true, true),
            _ => return Err("not a tinyasr model file (TZF1/TZF2/TZF3/TZF4/TZF5/TZF6/TZF7)"),
        };
        let mut cfg = BTreeMap::new();
        for _ in 0..r.u32()? {
            let k = r.str()?;
            let v = r.i32()?;
            cfg.insert(k, v);
        }
        let mut text = BTreeMap::new();
        if v3 {
            for _ in 0..r.u32()? {
                let k = r.str()?;
                text.insert(k, r.str()?);
            }
        }
        let mut t = BTreeMap::new();
        for _ in 0..r.u32()? {
            let k = r.str()?;
            let integer = v2 && r.u8()? == 1;
            let nd = r.u8()? as usize;
            let dims = (0..nd).map(|_| r.u32()).collect::<R<Vec<_>>>()?;
            let n = dims.iter().try_fold(1usize, |a, &d| a.checked_mul(d)).ok_or(BAD)?;
            if !integer {
                r.align4()?;
                let len = n.checked_mul(4).ok_or(BAD)?;
                let off = r.skip(len)?;
                t.insert(k, (dims, TensorMeta::F32 { off, len }));
                continue;
            }
            let (bits, group, st) = (r.u8()?, r.u32()?, r.u8()?);
            if dims.is_empty() || n == 0 || group == 0 {
                return Err(BAD);
            }
            r.align4()?;
            let rows = dims[0];
            let row = (n / rows).div_ceil(group).checked_mul(group).ok_or(BAD)?;
            let total = rows.checked_mul(row).ok_or(BAD)?;
            let raw_len = match bits {
                8 => total,
                4 => total.div_ceil(2),
                _ => return Err("model file: unsupported integer width"),
            };
            let raw_off = r.skip(raw_len)?;
            r.align4()?;
            let ns = total / group;
            let scale_len = ns.checked_mul(if st == 1 { 2 } else { 4 }).ok_or(BAD)?;
            let scale_off = r.skip(scale_len)?;
            t.insert(k, (dims, TensorMeta::Int { bits, group, row, raw_off, raw_len, scale_off, scale_len, st }));
        }
        let pieces = (0..r.u32()?).map(|_| r.str()).collect::<R<Vec<_>>>()?;
        Ok(Tensors { cfg, text, t, src: r.into_source(), pieces })
    }

    /// A setting, which must lie in lo..=hi.
    pub(crate) fn c(&self, k: &str, lo: usize, hi: usize) -> R<usize> {
        let v = *self.cfg.get(k).ok_or(SETTING)?;
        usize::try_from(v).ok().filter(|v| (lo..=hi).contains(v)).ok_or(SETTING)
    }

    fn get(&mut self, k: &str) -> R<(Vec<usize>, Vec<f32>)> {
        let (d, v) = self.take(k)?;
        let v = v.f32(&d); // integer tensors always have a row dimension (parse)
        Ok((d, v))
    }

    /// A tensor of exactly n values.
    pub(crate) fn vec(&mut self, k: &str, n: usize) -> R<Vec<f32>> {
        let v = self.get(k)?.1;
        if v.len() == n { Ok(v) } else { Err(SHAPE) }
    }

    /// A tensor of lo..=hi values.
    fn vec_in(&mut self, k: &str, lo: usize, hi: usize) -> R<Vec<f32>> {
        let v = self.get(k)?.1;
        if (lo..=hi).contains(&v.len()) { Ok(v) } else { Err(SHAPE) }
    }

    pub(crate) fn scalar(&mut self, k: &str) -> R<f32> {
        Ok(self.vec(k, 1)?[0])
    }

    /// The tensor itself (f32 or integer codes), removed and read from the backing source.
    pub(crate) fn take(&mut self, k: &str) -> R<(Vec<usize>, Data<'a>)> {
        let (dims, meta) = self.t.remove(k).ok_or(MISSING)?;
        let data = match meta {
            TensorMeta::F32 { off, len } => {
                let raw = self.src.read_slice(off, len)?;
                let v = raw.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
                Data::F32(v)
            }
            TensorMeta::Int { bits, group, row, raw_off, raw_len, scale_off, scale_len, st } => {
                let raw = self.src.read_slice(raw_off, raw_len)?;
                let sraw = self.src.read_slice(scale_off, scale_len)?;
                let scale = if st == 1 {
                    sraw.chunks_exact(2).map(|c| f16(u16::from_le_bytes([c[0], c[1]]))).collect()
                } else {
                    sraw.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
                };
                Data::Int(Ints { bits, group, row, scale, raw })
            }
        };
        Ok((dims, data))
    }

    pub(crate) fn has(&self, k: &str) -> bool {
        self.t.contains_key(k)
    }

    /// `k`.weight (n x kk; n None: any n >= 1) and, with `bias`, `k`.bias (n). Integer weights stay integer (`Quant`)
    /// when the groups tile the row exactly; otherwise f32.
    pub(crate) fn linear(&mut self, k: &str, bias: bool, n: Option<usize>, kk: usize) -> R<Linear> {
        let b = if bias { Some(crate::compat::cat2(k, ".bias")) } else { None };
        self.linear_named(&crate::compat::cat2(k, ".weight"), b.as_deref(), n, kk)
    }

    /// A 3x3 convolution `k` (cout x cin x 3 x 3, with bias) as a Linear over im2col rows with tap-major columns:
    /// column (a * 3 + b) * cin + ci is PyTorch's ci * 9 + a * 3 + b. Integer weights stay integer when one group
    /// spans the row (the reordering keeps every group's set of weights); otherwise f32.
    pub(crate) fn conv_linear(&mut self, k: &str, cout: usize, cin: usize) -> R<Linear> {
        let kk = 9 * cin;
        let (d, data) = self.take(&crate::compat::cat2(k, ".weight"))?;
        if d.first() != Some(&cout) || d[1..].iter().product::<usize>() != kk {
            return Err(SHAPE);
        }
        let b = Some(self.vec(&crate::compat::cat2(k, ".bias"), cout)?);
        let perm = |p: usize| (p % cin) * 9 + p / cin;
        let w = match data {
            Data::Int(q) if q.row == kk && q.group == kk && kk % 16 == 0 => {
                Weight::Int(Quant::new(cout, kk, kk, q.bits == 4, |j, p| q.code(j, perm(p)), |j, _| q.scale(j, 0)))
            }
            data => {
                let v = data.f32(&d);
                let pv: Vec<f32> = (0..cout * kk).map(|i| v[(i / kk) * kk + perm(i % kk)]).collect();
                Weight::F32(Packed::from_rows(&pv, cout, kk))
            }
        };
        Ok(Linear { w, b })
    }

    /// As `linear`, for tensors not named X.weight / X.bias (the LSTM's weight_ih_l0 ...).
    #[cold]
    fn linear_named(&mut self, name: &str, bias: Option<&str>, n: Option<usize>, kk: usize) -> R<Linear> {
        let (d, data) = self.take(name)?;
        let rows = *d.first().ok_or(SHAPE)?;
        let cols: usize = d[1..].iter().product();
        if rows == 0 || n.is_some_and(|n| n != rows) || cols != kk || kk == 0 {
            return Err(SHAPE);
        }
        let b = match bias {
            Some(k) => Some(self.vec(k, rows)?),
            None => None,
        };
        let w = match data {
            // integer weights stay integer (int4 packed two per byte) when the groups tile the row in steps of 16
            Data::Int(q) if q.row == kk && q.group % 16 == 0 => {
                Weight::Int(Quant::new(rows, kk, q.group, q.bits == 4, |j, p| q.code(j, p), |j, c| q.scale(j, c * q.group)))
            }
            data => Weight::F32(Packed::from_rows(&data.f32(&d), rows, kk)),
        };
        Ok(Linear { w, b })
    }
}

// ---------------------------------------------------------------------------------------------- pieces
