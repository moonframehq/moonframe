//! The text in a picture, read on this machine by Apple's Vision.

#![allow(
    unsafe_code,
    reason = "Vision's image handler is made with an unsafe initializer; see SAFETY"
)]

use {
    objc2::{AllocAnyThread as _, rc::Retained},
    objc2_foundation::{NSArray, NSDictionary, NSString, NSURL},
    objc2_vision::{
        VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
    },
    std::path::Path,
};

/// The words Vision reads in the picture at `path`, a line each, top first.
/// The accurate model does not load on every machine (a virtual Mac may lack
/// what it needs), so the fast one reads the picture where it fails.
pub(super) fn text(path: &Path) -> Result<String, String> {
    text_at(path, VNRequestTextRecognitionLevel::Accurate).or_else(|error| {
        tracing::debug!("reading the text fast instead: {error}");
        text_at(path, VNRequestTextRecognitionLevel::Fast)
    })
}

fn text_at(path: &Path, level: VNRequestTextRecognitionLevel) -> Result<String, String> {
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        // SAFETY: a file URL and no options, on a handler made here.
        let handler = unsafe {
            VNImageRequestHandler::initWithURL_options(
                VNImageRequestHandler::alloc(),
                &url,
                &NSDictionary::new(),
            )
        };
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(level);
        request.setUsesLanguageCorrection(true);
        let as_request: Retained<VNRequest> =
            Retained::into_super(Retained::into_super(request.clone()));
        handler
            .performRequests_error(&NSArray::from_retained_slice(&[as_request]))
            .map_err(|error| format!("cannot read the text: {}", error.localizedDescription()))?;
        let lines: Vec<String> = request
            .results()
            .map(|found| {
                found
                    .iter()
                    .filter_map(|line| line.topCandidates(1).firstObject())
                    .map(|best| best.string().to_string())
                    .collect()
            })
            .unwrap_or_default();
        Ok(lines.join("\n"))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_words_in_a_picture_are_read_on_this_machine() {
        let picture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/screenshots/document/light.png");
        let text = super::text(&picture);
        assert!(
            text.as_ref()
                .is_ok_and(|text| text.contains("Acme briefing")),
            "{text:?}"
        );
    }
}
