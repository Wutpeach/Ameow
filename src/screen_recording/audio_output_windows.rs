use std::{
    cell::Cell,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
    },
    System::{
        Com::{CLSCTX_ALL, CoCreateInstance},
        WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
};

struct Apartment;
impl Apartment {
    fn open() -> Result<Self, String> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map_err(|error| format!("Initialize native preview audio: {error}"))?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(super) struct AudioOutput {
    render: IAudioRenderClient,
    client: IAudioClient,
    capacity: u32,
    submitted: u64,
    completed: Cell<u64>,
    started: bool,
    _apartment: Apartment,
}
impl AudioOutput {
    pub(super) fn open() -> Result<Self, String> {
        let apartment = Apartment::open()?;
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|error| format!("Find preview playback device: {error}"))?;
        let endpoint = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|error| format!("No default playback device for preview: {error}"))?;
        let client: IAudioClient = unsafe { endpoint.Activate(CLSCTX_ALL, None) }
            .map_err(|error| format!("Open preview playback device: {error}"))?;
        let format = WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                1_000_000,
                0,
                &format,
                None,
            )
        }
        .map_err(|error| format!("Initialize preview playback stream: {error}"))?;
        let capacity = unsafe { client.GetBufferSize() }.map_err(|error| error.to_string())?;
        if capacity == 0 {
            return Err("The preview playback device returned an empty buffer".into());
        }
        let render = unsafe { client.GetService() }.map_err(|error| error.to_string())?;
        Ok(Self {
            render,
            client,
            capacity,
            submitted: 0,
            completed: Cell::new(0),
            started: false,
            _apartment: apartment,
        })
    }

    pub(super) fn write(&mut self, pcm: &[f32], stop: &AtomicBool) -> Result<(), String> {
        if pcm.len() % 2 != 0 {
            return Err("Preview PCM is not complete interleaved stereo".into());
        }
        let mut offset = 0;
        let mut progress = Instant::now();
        while offset < pcm.len() && !stop.load(Ordering::Acquire) {
            let queued = unsafe { self.client.GetCurrentPadding() }
                .map_err(|error| format!("Read preview playback position: {error}"))?;
            let available = self.capacity.saturating_sub(queued);
            if available == 0 {
                if progress.elapsed() > Duration::from_secs(3) {
                    return Err("The preview playback device stopped consuming audio".into());
                }
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            let frames = ((pcm.len() - offset) / 2).min(available as usize) as u32;
            let buffer = unsafe { self.render.GetBuffer(frames) }
                .map_err(|error| format!("Acquire preview playback buffer: {error}"))?;
            if buffer.is_null() {
                let _ = unsafe {
                    self.render
                        .ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                };
                return Err("The preview playback device returned an invalid buffer".into());
            }
            let samples = frames as usize * 2;
            unsafe { ptr::copy_nonoverlapping(pcm.as_ptr().add(offset), buffer.cast(), samples) };
            unsafe { self.render.ReleaseBuffer(frames, 0) }
                .map_err(|error| format!("Commit preview playback samples: {error}"))?;
            self.submitted += u64::from(frames);
            offset += samples;
            if !self.started {
                unsafe { self.client.Start() }
                    .map_err(|error| format!("Start native preview sound: {error}"))?;
                self.started = true;
            }
            progress = Instant::now();
        }
        Ok(())
    }

    pub(super) fn played_frames(&self) -> u64 {
        if let Ok(queued) = unsafe { self.client.GetCurrentPadding() } {
            self.completed.set(
                self.completed
                    .get()
                    .max(self.submitted.saturating_sub(u64::from(queued))),
            );
        }
        self.completed.get()
    }

    pub(super) fn drain(&mut self, stop: &AtomicBool) -> Result<(), String> {
        let started = Instant::now();
        while self.started && !stop.load(Ordering::Acquire) {
            let queued = unsafe { self.client.GetCurrentPadding() }
                .map_err(|error| format!("Settle preview sound: {error}"))?;
            if queued == 0 {
                self.completed.set(self.submitted);
                return Ok(());
            }
            if started.elapsed() > Duration::from_secs(5) {
                return Err("Preview sound did not drain from the playback device".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    pub(super) fn close(&mut self) -> Result<(), String> {
        unsafe { self.client.Stop() }.map_err(|error| format!("Stop preview sound: {error}"))?;
        self.started = false;
        unsafe { self.client.Reset() }
            .map_err(|error| format!("Release queued preview sound: {error}"))
    }
}
impl Drop for AudioOutput {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
