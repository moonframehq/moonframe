//! Apple's on-device recognizer, `SFSpeechRecognizer`, on a take's file,
//! or a media file's audio a piece at a time for its words' times.
//! Recognition never leaves the machine: a language without an on-device
//! model is reported as not ready rather than sent to Apple's servers.

// The framework's bindings are all `unsafe`.
#![allow(unsafe_code)]

use {
    super::{Cancel, FileRequest},
    crate::words::{Wav, Word},
    block2::RcBlock,
    objc2::{AllocAnyThread, rc::Retained},
    objc2_foundation::{NSBundle, NSError, NSLocale, NSOperationQueue, NSString, NSURL},
    objc2_speech::{
        SFSpeechRecognitionResult, SFSpeechRecognitionTaskState, SFSpeechRecognizer,
        SFSpeechRecognizerAuthorizationStatus, SFSpeechURLRecognitionRequest,
    },
    std::{
        path::Path,
        sync::mpsc::{self, RecvTimeoutError},
        time::{Duration, Instant},
    },
};

const USAGE_KEY: &str = "NSSpeechRecognitionUsageDescription";
const TIMEOUT: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(100);
/// How long the user may take to answer the system's question.
const ASKING: Duration = Duration::from_secs(120);
/// The longest piece of a media file recognized at once, in seconds; each
/// ends at a quiet moment.
const PIECE: f64 = 55.0;
/// `kAFAssistantErrorDomain`'s "No speech detected": a silent piece.
const NO_SPEECH: isize = 1110;

/// Asking for speech recognition aborts a process whose Info.plist doesn't
/// say why, which is any run outside a bundle (`just run`). So nothing may
/// touch the recognizer's authorization before this says yes.
fn declared() -> bool {
    let bundle = NSBundle::mainBundle();
    bundle
        .infoDictionary()
        .is_some_and(|info| info.objectForKey(&NSString::from_str(USAGE_KEY)).is_some())
}

fn recognizer(language: Option<&str>) -> Option<Retained<SFSpeechRecognizer>> {
    // SAFETY: plain constructors; a locale it can't serve gives `None`.
    unsafe {
        match language {
            Some(language) => {
                let locale = NSLocale::initWithLocaleIdentifier(
                    NSLocale::alloc(),
                    &NSString::from_str(language),
                );
                SFSpeechRecognizer::initWithLocale(SFSpeechRecognizer::alloc(), &locale)
            },
            None => SFSpeechRecognizer::init(SFSpeechRecognizer::alloc()),
        }
    }
}

pub(super) fn check(language: Option<&str>) -> Option<String> {
    if !declared() {
        return Some("Apple dictation needs the installed app, not a run from source".into());
    }
    // SAFETY: the usage string is declared, so reading the status is safe.
    let status = unsafe { SFSpeechRecognizer::authorizationStatus() };
    if status == SFSpeechRecognizerAuthorizationStatus::Denied
        || status == SFSpeechRecognizerAuthorizationStatus::Restricted
    {
        return Some("Allow speech recognition in System Settings > Privacy & Security".into());
    }
    let Some(recognizer) = recognizer(language) else {
        return Some("Apple dictation doesn't support this language".into());
    };
    // SAFETY: a plain getter on an object we hold.
    if unsafe { recognizer.supportsOnDeviceRecognition() } {
        None
    } else {
        Some("Turn on Dictation in System Settings > Keyboard to get the on-device model".into())
    }
}

/// Asks the user the first time; later answers are the system's memory.
fn authorize(cancel: &Cancel) -> Result<(), String> {
    if cancel.is_set() {
        return Err("Cancelled".into());
    }
    // SAFETY: only reached after `declared`, by way of `transcribe`.
    let status = unsafe { SFSpeechRecognizer::authorizationStatus() };
    if status == SFSpeechRecognizerAuthorizationStatus::Authorized {
        return Ok(());
    }
    let (answered, answer) = mpsc::channel();
    let handler = RcBlock::new(move |status: SFSpeechRecognizerAuthorizationStatus| {
        let _ = answered.send(status);
    });
    // SAFETY: the block is retained by the call and may run on any thread;
    // the channel it holds is `Send`.
    unsafe { SFSpeechRecognizer::requestAuthorization(&handler) };
    let started = Instant::now();
    loop {
        match answer.recv_timeout(POLL) {
            Ok(SFSpeechRecognizerAuthorizationStatus::Authorized) => {
                return if cancel.is_set() {
                    Err("Cancelled".into())
                } else {
                    Ok(())
                };
            },
            Ok(_) => return Err("Speech recognition isn't allowed".into()),
            Err(RecvTimeoutError::Timeout) if cancel.is_set() => {
                return Err("Cancelled".into());
            },
            Err(RecvTimeoutError::Timeout) if started.elapsed() >= ASKING => {
                return Err("No answer about speech recognition".into());
            },
            Err(RecvTimeoutError::Timeout) => {},
            Err(RecvTimeoutError::Disconnected) => {
                return Err("No answer about speech recognition".into());
            },
        }
    }
}

pub(super) fn transcribe(
    file: &Path,
    language: Option<&str>,
    cancel: &Cancel,
) -> Result<String, String> {
    if !declared() {
        return Err("Apple dictation needs the installed app, not a run from source".into());
    }
    authorize(cancel)?;
    if cancel.is_set() {
        return Err("Cancelled".into());
    }
    let recognizer = recognizer(language).ok_or("Apple dictation doesn't support this language")?;
    // SAFETY: results go to a queue of their own, as the app's main thread
    // is GPUI's.
    unsafe { recognizer.setQueue(&NSOperationQueue::new()) };
    let pieces = recognize(&recognizer, file, cancel)?;
    let texts: Vec<&str> = pieces.iter().map(|piece| piece.text.trim()).collect();
    Ok(texts.join(" ").trim().to_owned())
}

/// One final result: its words, and the text they make.
struct Piece {
    text: String,
    words: Vec<Word>,
}

/// Adds `next` to the results before it. What was said comes back as several
/// when it had pauses; one that starts again from the top holds the others.
fn add(pieces: &mut Vec<Piece>, next: Piece) {
    let Some(first) = next.words.first() else {
        return;
    };
    // A cumulative result can start at exactly the same timestamp as
    // a one-word final. Keep any earlier, disjoint results.
    while let Some(previous) = pieces.last_mut() {
        let keep = previous
            .words
            .partition_point(|word| word.start < first.start);
        if keep == previous.words.len() {
            break;
        }
        if keep == 0 {
            pieces.pop();
            continue;
        }
        // Only the tail overlaps. Preserve the earlier words in both
        // timed transcripts and plain dictation.
        previous.words.truncate(keep);
        previous.text = previous
            .words
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        break;
    }
    pieces.push(next);
}

/// A media file's words: its audio at `file` recognized a piece at a time,
/// each word's times in seconds of the whole.
pub(super) fn words(
    file: &Path,
    language: Option<&str>,
    request: &FileRequest,
) -> Result<Vec<Word>, String> {
    if !declared() {
        return Err("Apple dictation needs the installed app, not a run from source".into());
    }
    authorize(request.cancel)?;
    let recognizer = recognizer(language).ok_or("Apple dictation doesn't support this language")?;
    // SAFETY: a plain getter, and a queue of its own as in `transcribe`.
    unsafe {
        if !recognizer.supportsOnDeviceRecognition() {
            return Err(
                "Turn on Dictation in System Settings > Keyboard to get the on-device model".into(),
            );
        }
        recognizer.setQueue(&NSOperationQueue::new());
    }
    let wav = Wav::open(file)?;
    let pieces = wav.pieces(PIECE)?;
    let folder = tempfile::Builder::new()
        .prefix("moonframe-words-")
        .tempdir()
        .map_err(|error| format!("Could not cut the audio: {error}"))?;
    let mut words = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        (request.progress)(index as f32 / pieces.len() as f32);
        let path = folder.path().join(format!("{index}.wav"));
        wav.write_piece(piece, &path)?;
        let offset = wav.seconds_at(piece.start);
        words.extend(
            recognize(&recognizer, &path, request.cancel)?
                .into_iter()
                .flat_map(|piece| piece.words)
                .map(|mut word| {
                    word.start += offset;
                    word.end += offset;
                    word
                }),
        );
    }
    (request.progress)(1.0);
    Ok(words)
}

/// What was said in `file`, its times in seconds of it; nothing for silence.
fn recognize(
    recognizer: &SFSpeechRecognizer,
    file: &Path,
    cancel: &Cancel,
) -> Result<Vec<Piece>, String> {
    let url = NSURL::from_file_path(file).ok_or("The audio has no usable path")?;
    let (found, heard) = mpsc::channel::<Result<Option<Piece>, String>>();
    let handler = RcBlock::new(
        move |result: *mut SFSpeechRecognitionResult, error: *mut NSError| {
            // SAFETY: the framework passes valid objects or null, for the
            // length of this call.
            let (result, error) = unsafe { (result.as_ref(), error.as_ref()) };
            if let Some(error) = error {
                let _ = found.send(if error.code() == NO_SPEECH {
                    Ok(None)
                } else {
                    Err(error.localizedDescription().to_string())
                });
            } else if let Some(result) = result
                // SAFETY: a plain getter on a live result.
                && unsafe { result.isFinal() }
            {
                let _ = found.send(Ok(Some(piece(result))));
            }
        },
    );
    // SAFETY: the block and request are retained by the task; the queue was
    // set by the caller.
    let task = unsafe {
        let request = SFSpeechURLRecognitionRequest::initWithURL(
            SFSpeechURLRecognitionRequest::alloc(),
            &url,
        );
        request.setRequiresOnDeviceRecognition(true);
        request.setShouldReportPartialResults(false);
        request.setAddsPunctuation(true);
        recognizer.recognitionTaskWithRequest_resultHandler(&request, &handler)
    };
    let started = Instant::now();
    let mut pieces: Vec<Piece> = Vec::new();
    loop {
        match heard.recv_timeout(POLL) {
            Ok(Ok(Some(next))) => add(&mut pieces, next),
            // No more speech: an error is a task's last word.
            Ok(Ok(None)) => return Ok(pieces),
            Ok(Err(error)) => {
                // SAFETY: cancelling a task we hold.
                unsafe { task.cancel() };
                return Err(error);
            },
            Err(RecvTimeoutError::Timeout) if cancel.is_set() => {
                // SAFETY: as above.
                unsafe { task.cancel() };
                return Err("Cancelled".into());
            },
            Err(RecvTimeoutError::Timeout) if started.elapsed() >= TIMEOUT => {
                // SAFETY: as above.
                unsafe { task.cancel() };
                return Err("Apple dictation took too long".into());
            },
            // SAFETY: a plain getter on a task we hold.
            Err(RecvTimeoutError::Timeout)
                if unsafe { task.state() } == SFSpeechRecognitionTaskState::Completed =>
            {
                // What it said as it completed may still be on its way.
                while let Ok(Ok(next)) = heard.recv_timeout(POLL) {
                    next.into_iter().for_each(|next| add(&mut pieces, next));
                }
                return Ok(pieces);
            },
            Err(RecvTimeoutError::Timeout) => {},
            Err(RecvTimeoutError::Disconnected) => return Ok(pieces),
        }
    }
}

fn piece(result: &SFSpeechRecognitionResult) -> Piece {
    // SAFETY: plain getters on a live result.
    let text = unsafe { result.bestTranscription().formattedString() };
    Piece {
        text: text.to_string(),
        words: segments(result),
    }
}

/// A result's words with their times. A segment's own text leaves out the
/// punctuation the recognizer added, so each word runs to where the next
/// begins in the whole text.
fn segments(result: &SFSpeechRecognitionResult) -> Vec<Word> {
    // SAFETY: plain getters on a live result and its transcription.
    unsafe {
        let best = result.bestTranscription();
        let text: Vec<u16> = best.formattedString().to_string().encode_utf16().collect();
        let segments = best.segments();
        let count = segments.count();
        let ranges: Vec<_> = (0..count)
            .map(|index| segments.objectAtIndex(index).substringRange())
            .collect();
        (0..count)
            .map(|index| {
                let segment = segments.objectAtIndex(index);
                let from = ranges[index].location.min(text.len());
                let to = ranges
                    .get(index + 1)
                    .map_or(text.len(), |next| next.location)
                    .clamp(from, text.len());
                let piece = String::from_utf16_lossy(&text[from..to]);
                let word = if piece.trim().is_empty() {
                    segment.substring().to_string()
                } else {
                    piece.trim().to_owned()
                };
                let start = segment.timestamp();
                Word {
                    text: word,
                    start,
                    end: start + segment.duration(),
                    confidence: Some(segment.confidence()),
                    ..Word::default()
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Piece, Word, add};

    fn piece(text: &str, start: f64) -> Piece {
        let word = Word {
            text: text.to_owned(),
            start,
            ..Word::default()
        };
        Piece {
            text: text.to_owned(),
            words: vec![word],
        }
    }

    #[test]
    fn a_cumulative_result_replaces_a_single_word_at_the_same_time() {
        let mut pieces = vec![piece("Ready.", 0.0), piece("Go", 2.0)];
        add(&mut pieces, piece("Go home.", 2.0));
        let texts: Vec<_> = pieces.iter().map(|piece| piece.text.as_str()).collect();
        assert_eq!(texts, ["Ready.", "Go home."]);
    }

    #[test]
    fn a_revision_of_the_last_word_keeps_the_beginning() {
        let mut first = piece("Please", 0.0);
        first.text = "Please go".into();
        first.words.push(Word {
            text: "go".into(),
            start: 1.0,
            ..Word::default()
        });
        let mut pieces = vec![first];
        add(&mut pieces, piece("go home.", 1.0));
        assert_eq!(pieces[0].text, "Please");
        assert_eq!(pieces[0].words[0].text, "Please");
        assert!(pieces[0].words.get(1).is_none());
        assert_eq!(pieces[1].text, "go home.");
    }

    #[test]
    fn every_part_of_what_was_said_is_kept_once() {
        let mut pieces = Vec::new();
        add(&mut pieces, piece("Look at the disk.", 0.0));
        add(&mut pieces, piece("Then clean it.", 4.0));
        let texts = |pieces: &[Piece]| -> Vec<String> {
            pieces.iter().map(|piece| piece.text.clone()).collect()
        };
        assert_eq!(texts(&pieces), ["Look at the disk.", "Then clean it."]);
        // One that holds them all takes their place.
        add(&mut pieces, piece("Look at the disk. Then clean it.", 0.0));
        assert_eq!(texts(&pieces), ["Look at the disk. Then clean it."]);
    }
}
