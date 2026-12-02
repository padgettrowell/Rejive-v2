Type: research
Status: open
Blocked by: 

# Audio stack

## Question

What decode/output stack should Rejive v2 use? Evaluate candidates (e.g. Symphonia for decoding, cpal / rodio for output, alternatives such as ffmpeg bindings or platform-native decoders) on: format support (mp3 and flac required; wav, ogg, aac/m4a, alac, opus nice-to-have; wma may be dropped), sound quality (decoder accuracy, sample format/bit depth handling, resampling quality and where resampling happens), gapless playback, seek accuracy, latency to start, tag + embedded art reading (e.g. lofty), and binary size. Note how each candidate interacts with bit-perfect output (see 'Bit-perfect playback').
