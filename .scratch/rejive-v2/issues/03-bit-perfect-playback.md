Type: research
Status: open
Blocked by: 

# Bit-perfect playback

## Question

What does 'bit-perfect' playback actually mean, and can Rejive v2 achieve it on Windows and macOS? Explain in plain terms: what alters samples on the way to the DAC (OS mixer, resampling to the device rate, digital volume, dither, effects/enhancements), and how to avoid each. Per platform: WASAPI exclusive mode vs shared, ASIO; CoreAudio hog mode, setting the device nominal sample rate per Track, integer mode. Cover the user-visible trade-offs (other apps go silent in exclusive mode, volume control must move to the DAC/OS, sample-rate switching clicks/gaps), how to verify bit-perfection, and which Rust crates or APIs expose these controls.
