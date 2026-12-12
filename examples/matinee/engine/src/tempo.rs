//! Stretches resampled interleaved audio without changing pitch. A fresh
//! graph after a seek cannot leak buffered samples from the old timeline.
use ffmpeg_next::{self as ffmpeg, ChannelLayout, filter, frame::Audio};

pub struct Tempo(filter::Graph);

impl Tempo {
    pub fn new(speed: f64, rate: u32, layout: ChannelLayout) -> Result<Self, String> {
        let mut graph = filter::Graph::new();
        let args = format!(
            "time_base=1/{rate}:sample_rate={rate}:sample_fmt=flt:channel_layout=0x{:x}",
            layout.bits()
        );
        let error = |e: ffmpeg::Error| format!("playback speed: {e}");
        for (name, kind, options) in [("in", "abuffer", args.as_str()), ("out", "abuffersink", "")]
        {
            graph
                .add(
                    &filter::find(kind).ok_or("missing FFmpeg audio filter")?,
                    name,
                    options,
                )
                .map_err(error)?;
        }
        // Beyond 2x, a single atempo skips samples.
        let spec = if speed > 2. {
            format!("atempo=2,atempo={}", speed / 2.)
        } else {
            format!("atempo={speed}")
        };
        graph
            .output("in", 0)
            .and_then(|output| output.input("out", 0))
            .and_then(|io| io.parse(&spec))
            .map_err(error)?;
        graph.validate().map_err(error)?;
        Ok(Self(graph))
    }

    pub fn process(
        &mut self,
        input: Option<&Audio>,
        mut emit: impl FnMut(&Audio),
    ) -> Result<(), String> {
        let mut source = self.0.get("in").ok_or("no tempo input")?;
        match input {
            Some(frame) => source.source().add(frame),
            None => source.source().flush(),
        }
        .map_err(|error| error.to_string())?;
        let mut sink = self.0.get("out").ok_or("no tempo output")?;
        loop {
            let mut frame = Audio::empty();
            match sink.sink().frame(&mut frame) {
                Ok(()) => emit(&frame),
                Err(
                    ffmpeg::Error::Eof
                    | ffmpeg::Error::Other {
                        errno: ffmpeg::error::EAGAIN,
                    },
                ) => return Ok(()),
                Err(error) => return Err(error.to_string()),
            }
        }
    }
}
