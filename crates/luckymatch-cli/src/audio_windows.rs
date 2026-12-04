#[cfg(any(windows, target_os = "linux"))]
mod imp {
    use std::time::Instant;

    use anyhow::{bail, Result};
    use luckymatch_core::audio::{rms_level, to_mono_16khz_i16_from_f32};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CaptureSource {
        Loopback,
        Mic,
    }

    pub struct CapturedAudio {
        pub samples_16khz_mono: Vec<i16>,
        pub capture_start: Instant,
        pub rms: f32,
    }

    #[cfg(windows)]
    pub fn capture_audio(source: CaptureSource, seconds: f32) -> Result<CapturedAudio> {
        use std::collections::VecDeque;
        use std::time::Duration;
        use anyhow::Context;
        use wasapi::{
            initialize_mta, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
        };

        let seconds = seconds.clamp(2.0, 15.0);
        let _ = initialize_mta();

        let enumerator = DeviceEnumerator::new().context("failed to create WASAPI enumerator")?;
        let device = match source {
            CaptureSource::Loopback => enumerator
                .get_default_device(Direction::Render)
                .context("no default playback device for loopback")?,
            CaptureSource::Mic => enumerator
                .get_default_device(Direction::Capture)
                .context("no default microphone capture device")?,
        };

        let mut audio_client = device
            .get_iaudioclient()
            .context("failed to get IAudioClient")?;

        let sample_rate = 48_000usize;
        let channels = 2usize;
        let desired_format =
            WaveFormat::new(32, 32, SampleType::Float, sample_rate, channels, None);
        let blockalign = desired_format.get_blockalign() as usize;

        let (def_time, _) = audio_client.get_device_period()?;
        let mode = StreamMode::PollingShared {
            autoconvert: true,
            buffer_duration_hns: def_time.max(200_000), // >= 20ms
        };

        audio_client
            .initialize_client(&desired_format, Direction::Capture, mode, None)
            .context("failed to initialize WASAPI capture client")?;

        let capture_client = audio_client
            .get_audiocaptureclient()
            .context("failed to get IAudioCaptureClient")?;

        let target_frames = (sample_rate as f32 * seconds).round() as usize;
        let target_bytes = target_frames * blockalign;
        let mut raw_bytes: Vec<u8> = Vec::with_capacity(target_bytes + blockalign * 1024);
        let mut sample_queue: VecDeque<u8> = VecDeque::with_capacity(blockalign * 4096);

        audio_client
            .start_stream()
            .context("failed to start WASAPI capture stream")?;

        let mut capture_start: Option<Instant> = None;
        let deadline = Instant::now() + Duration::from_secs_f32(seconds + 8.0);

        while raw_bytes.len() < target_bytes {
            if Instant::now() > deadline {
                let _ = audio_client.stop_stream();
                if raw_bytes.is_empty() {
                    bail!(
                        "no audio frames received within timeout (if using loopback, make sure audio is playing)"
                    );
                }
                break;
            }

            let next_frames = capture_client.get_next_packet_size()?.unwrap_or(0);
            if next_frames > 0 {
                if capture_start.is_none() {
                    capture_start = Some(Instant::now());
                }
                capture_client.read_from_device_to_deque(&mut sample_queue)?;
                while let Some(b) = sample_queue.pop_front() {
                    raw_bytes.push(b);
                    if raw_bytes.len() >= target_bytes {
                        break;
                    }
                }
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        let _ = audio_client.stop_stream();

        let anchor = capture_start.unwrap_or_else(Instant::now);
        let sample_count = raw_bytes.len() / 4;
        let mut floats = Vec::with_capacity(sample_count);
        for chunk in raw_bytes.chunks_exact(4) {
            floats.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }

        let mono_16khz = to_mono_16khz_i16_from_f32(&floats, sample_rate as u32, channels as u16);
        let rms = rms_level(&mono_16khz);

        Ok(CapturedAudio {
            samples_16khz_mono: mono_16khz,
            capture_start: anchor,
            rms,
        })
    }

    #[cfg(target_os = "linux")]
    pub fn capture_audio(source: CaptureSource, seconds: f32) -> Result<CapturedAudio> {
        use std::io::Read;
        use std::process::{Command, Stdio};
        use anyhow::Context;

        let seconds = seconds.clamp(2.0, 15.0);
        let sample_rate = 48_000usize;
        let channels = 2usize;
        let blockalign = channels * 4;
        let target_bytes = (sample_rate as f32 * seconds).round() as usize * blockalign;

        let device = match source {
            CaptureSource::Loopback => {
                let out = Command::new("pactl")
                    .arg("get-default-sink")
                    .output()
                    .context("failed to run pactl get-default-sink")?;
                let sink = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !out.status.success() || sink.is_empty() {
                    bail!("no default audio sink found for loopback");
                }
                Some(if sink.ends_with(".monitor") {
                    sink
                } else {
                    format!("{sink}.monitor")
                })
            }
            CaptureSource::Mic => Command::new("pactl")
                .arg("get-default-source")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty()),
        };

        let mut cmd = Command::new("parec");
        cmd.args([
            "--rate=48000",
            "--channels=2",
            "--format=float32le",
            "--raw",
            "--latency-msec=40",
        ]);
        if let Some(dev) = &device {
            cmd.arg(format!("--device={dev}"));
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .context("failed to launch parec (install pipewire-pulse or pulseaudio-utils)")?;
        let mut stdout = child.stdout.take().context("failed to open parec stdout")?;

        let mut raw_bytes = Vec::with_capacity(target_bytes + 4096);
        let mut buf = [0u8; 4096];
        let mut capture_start: Option<Instant> = None;

        while raw_bytes.len() < target_bytes {
            let n = stdout.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if capture_start.is_none() {
                capture_start = Some(Instant::now());
            }
            let remaining = target_bytes - raw_bytes.len();
            raw_bytes.extend_from_slice(&buf[..n.min(remaining)]);
        }

        let _ = child.kill();
        let _ = child.wait();

        if raw_bytes.is_empty() {
            bail!("no audio frames received from parec");
        }

        let anchor = capture_start.unwrap_or_else(Instant::now);
        let mut floats = Vec::with_capacity(raw_bytes.len() / 4);
        for chunk in raw_bytes.chunks_exact(4) {
            floats.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }

        let mono_16khz = to_mono_16khz_i16_from_f32(&floats, sample_rate as u32, channels as u16);
        let rms = rms_level(&mono_16khz);

        Ok(CapturedAudio {
            samples_16khz_mono: mono_16khz,
            capture_start: anchor,
            rms,
        })
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use std::time::Instant;

    use anyhow::{bail, Result};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CaptureSource {
        Loopback,
        Mic,
    }

    pub struct CapturedAudio {
        pub samples_16khz_mono: Vec<i16>,
        pub capture_start: Instant,
        pub rms: f32,
    }

    pub fn capture_audio(_source: CaptureSource, _seconds: f32) -> Result<CapturedAudio> {
        bail!("WASAPI live capture is only available on Windows; use the `file` or `lyrics` subcommand")
    }
}

pub use imp::{capture_audio, CaptureSource};
