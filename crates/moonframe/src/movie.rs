//! Pictures as an .mp4 (H.264, no sound) that any site and phone takes,
//! encoded by the system. All of it waits: use it on a thread of its own.

#![allow(unsafe_code)]

use {
    block2::RcBlock,
    objc2::{
        Message as _,
        rc::{Retained, autoreleasepool},
        runtime::AnyObject,
    },
    objc2_av_foundation::{
        AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor,
        AVAssetWriterStatus, AVFileTypeMPEG4, AVMediaTypeVideo, AVVideoAverageBitRateKey,
        AVVideoCodecKey, AVVideoCodecTypeH264, AVVideoColorPrimaries_ITU_R_709_2,
        AVVideoColorPrimariesKey, AVVideoColorPropertiesKey, AVVideoCompressionPropertiesKey,
        AVVideoHeightKey, AVVideoProfileLevelH264HighAutoLevel, AVVideoProfileLevelKey,
        AVVideoTransferFunction_ITU_R_709_2, AVVideoTransferFunctionKey, AVVideoWidthKey,
        AVVideoYCbCrMatrix_ITU_R_709_2, AVVideoYCbCrMatrixKey,
    },
    objc2_core_foundation::CFRetained,
    objc2_core_media::CMTime,
    objc2_core_video::{
        CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool,
        CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey,
        kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
    },
    objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL},
    std::{
        path::Path,
        ptr::NonNull,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

/// Bits for each pixel of each picture: plenty for drawings, which sites
/// encode once more.
const BITS: f64 = 0.1;
/// The longest the system may take to accept a picture, or to finish.
const PATIENCE: Duration = Duration::from_secs(60);

type Settings = NSDictionary<NSString, AnyObject>;

pub(crate) struct Movie {
    writer: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    pictures: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    size: (usize, usize),
    rate: i32,
    /// How many pictures it has.
    count: i64,
}

impl Movie {
    /// A new file at `path`, where there is none, of pictures this wide and
    /// high, `rate` a second.
    pub(crate) fn new(path: &Path, size: (usize, usize), rate: usize) -> Result<Self, String> {
        let rate = i32::try_from(rate).map_err(|error| error.to_string())?;
        let url = NSURL::from_file_path(path).ok_or("not a path a file may have")?;
        autoreleasepool(|_| {
            // SAFETY: every constant is one macOS has, and both dictionaries
            // hold what their keys are documented to take.
            unsafe {
                let kind = AVFileTypeMPEG4.ok_or(OLD)?;
                let writer = AVAssetWriter::assetWriterWithURL_fileType_error(&url, kind)
                    .map_err(|error| error.localizedDescription().to_string())?;
                // Its index first, so that it plays as it loads.
                writer.setShouldOptimizeForNetworkUse(true);
                let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                    AVMediaTypeVideo.ok_or(OLD)?,
                    Some(&*encoding(size, rate)?),
                );
                input.setExpectsMediaDataInRealTime(false);
                let pictures = AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(
                    &input,
                    Some(&*layout(size)),
                );
                if !writer.canAddInput(&input) {
                    return Err("this Mac encodes no such video".to_owned());
                }
                writer.addInput(&input);
                let movie = Self {
                    writer,
                    input,
                    pictures,
                    size,
                    rate,
                    count: 0,
                };
                if !movie.writer.startWriting() {
                    return Err(movie.problem());
                }
                movie.writer.startSessionAtSourceTime(CMTime::new(0, rate));
                Ok(movie)
            }
        })
    }

    /// Adds a picture: its pixels by rows from the top, each blue, green, red
    /// and one unused.
    pub(crate) fn add(&mut self, pixels: &[u8]) -> Result<(), String> {
        autoreleasepool(|_| {
            self.wait()?;
            // SAFETY: the writer has started, which gives the pool.
            let pool = unsafe { self.pictures.pixelBufferPool() }.ok_or_else(|| self.problem())?;
            let buffer = filled(&pool, pixels, self.size)?;
            // SAFETY: the input is ready, and times only go up.
            let added = unsafe {
                self.pictures.appendPixelBuffer_withPresentationTime(
                    &buffer,
                    CMTime::new(self.count, self.rate),
                )
            };
            if !added {
                return Err(self.problem());
            }
            self.count += 1;
            Ok(())
        })
    }

    /// Ends the file, after which it can be read.
    pub(crate) fn finish(self) -> Result<(), String> {
        let (tell, told) = mpsc::channel();
        let done = RcBlock::new(move || {
            let _ = tell.send(());
        });
        autoreleasepool(|_| {
            // SAFETY: the writer is writing, and the block only sends on a
            // channel, from whichever thread calls it.
            unsafe {
                self.input.markAsFinished();
                self.writer
                    .endSessionAtSourceTime(CMTime::new(self.count, self.rate));
                self.writer.finishWritingWithCompletionHandler(&done);
            }
        });
        if told.recv_timeout(PATIENCE).is_err() {
            // Letting go of an encoder that is stuck waits for it, forever.
            std::mem::forget(self);
            return Err("the video never finished".to_owned());
        }
        // SAFETY: a plain read.
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Completed {
            Ok(())
        } else {
            Err(self.problem())
        }
    }

    /// Waits until the encoder takes another picture.
    fn wait(&self) -> Result<(), String> {
        let since = Instant::now();
        // SAFETY: plain reads.
        while !unsafe { self.input.isReadyForMoreMediaData() } {
            if unsafe { self.writer.status() } != AVAssetWriterStatus::Writing {
                return Err(self.problem());
            }
            if since.elapsed() > PATIENCE {
                return Err("the encoder stopped".to_owned());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    fn problem(&self) -> String {
        // SAFETY: a plain read.
        let error = unsafe { self.writer.error() };
        error.map_or_else(
            || "the video could not be encoded".to_owned(),
            |error| error.localizedDescription().to_string(),
        )
    }
}

/// What a constant missing from this macOS comes to.
const OLD: &str = "this macOS encodes no such video";

fn number(number: usize) -> Retained<AnyObject> {
    NSNumber::new_usize(number).into()
}

/// H.264 in the colors every player takes for granted.
fn encoding((width, height): (usize, usize), rate: i32) -> Result<Retained<Settings>, String> {
    let bits = (width * height) as f64 * f64::from(rate) * BITS;
    let text = |text: &NSString| -> Retained<AnyObject> { text.retain().into() };
    // SAFETY: constants of the system, checked for being there.
    unsafe {
        let colors: Retained<Settings> = NSDictionary::from_retained_objects(
            &[
                AVVideoColorPrimariesKey.ok_or(OLD)?,
                AVVideoTransferFunctionKey.ok_or(OLD)?,
                AVVideoYCbCrMatrixKey.ok_or(OLD)?,
            ],
            &[
                text(AVVideoColorPrimaries_ITU_R_709_2.ok_or(OLD)?),
                text(AVVideoTransferFunction_ITU_R_709_2.ok_or(OLD)?),
                text(AVVideoYCbCrMatrix_ITU_R_709_2.ok_or(OLD)?),
            ],
        );
        let compression: Retained<Settings> = NSDictionary::from_retained_objects(
            &[
                AVVideoAverageBitRateKey.ok_or(OLD)?,
                AVVideoProfileLevelKey.ok_or(OLD)?,
            ],
            &[
                number(bits as usize),
                text(AVVideoProfileLevelH264HighAutoLevel.ok_or(OLD)?),
            ],
        );
        Ok(NSDictionary::from_retained_objects(
            &[
                AVVideoCodecKey.ok_or(OLD)?,
                AVVideoWidthKey.ok_or(OLD)?,
                AVVideoHeightKey.ok_or(OLD)?,
                AVVideoColorPropertiesKey.ok_or(OLD)?,
                AVVideoCompressionPropertiesKey.ok_or(OLD)?,
            ],
            &[
                text(AVVideoCodecTypeH264.ok_or(OLD)?),
                number(width),
                number(height),
                colors.into(),
                compression.into(),
            ],
        ))
    }
}

/// How the pictures given are laid out.
fn layout((width, height): (usize, usize)) -> Retained<Settings> {
    // SAFETY: constants of the system; a `CFString` is an `NSString`.
    let keys = unsafe {
        [
            kCVPixelBufferPixelFormatTypeKey,
            kCVPixelBufferWidthKey,
            kCVPixelBufferHeightKey,
        ]
    };
    let keys = keys.map(|key| {
        let key: &NSString = key.as_ref();
        key
    });
    NSDictionary::from_retained_objects(&keys, &[
        number(kCVPixelFormatType_32BGRA as usize),
        number(width),
        number(height),
    ])
}

/// A buffer of `pool` with a picture's pixels in it.
fn filled(
    pool: &CVPixelBufferPool,
    pixels: &[u8],
    (width, height): (usize, usize),
) -> Result<CFRetained<CVPixelBuffer>, String> {
    let row = width * 4;
    if row == 0 || pixels.len() != row * height {
        return Err("a picture of another size".to_owned());
    }
    let mut made: *mut CVPixelBuffer = std::ptr::null_mut();
    // SAFETY: `made` is there to be written.
    let code =
        unsafe { CVPixelBufferPool::create_pixel_buffer(None, pool, NonNull::from(&mut made)) };
    let made = NonNull::new(made).ok_or_else(|| format!("no room for a picture ({code})"))?;
    // SAFETY: a new buffer, which is the caller's to release.
    let buffer = unsafe { CFRetained::from_raw(made) };
    let write = CVPixelBufferLockFlags(0);
    // SAFETY: unlocked below, once written.
    let code = unsafe { CVPixelBufferLockBaseAddress(&buffer, write) };
    if code != 0 {
        return Err(format!("no way to write a picture ({code})"));
    }
    let across = CVPixelBufferGetBytesPerRow(&buffer);
    let base = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
    let fits = !base.is_null() && across >= row;
    if fits {
        for (at, line) in pixels.chunks_exact(row).enumerate() {
            // SAFETY: the pool's buffers are `height` rows of `across` bytes,
            // at least `row`, and this one is locked.
            unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), base.add(at * across), row) };
        }
    }
    // SAFETY: locked above, with the same flags.
    unsafe { CVPixelBufferUnlockBaseAddress(&buffer, write) };
    if fits {
        Ok(buffer)
    } else {
        Err("no way to write a picture".to_owned())
    }
}
