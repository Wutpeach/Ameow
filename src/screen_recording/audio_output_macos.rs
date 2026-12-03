use std::{
    cell::Cell,
    ffi::c_void,
    mem, ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

type Queue = *mut c_void;
const BUFFER_FRAMES: usize = 2048;
const BUFFER_COUNT: usize = 3;

#[repr(C)]
struct StreamDescription {
    sample_rate: f64,
    format_id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits_per_channel: u32,
    reserved: u32,
}
#[repr(C)]
struct QueueBuffer {
    capacity: u32,
    data: *mut c_void,
    byte_size: u32,
    user_data: *mut c_void,
    packet_capacity: u32,
    packet_descriptions: *mut c_void,
    packet_count: u32,
}
#[repr(C)]
#[derive(Default)]
struct SmpteTime {
    subframes: i16,
    subframe_divisor: i16,
    counter: u32,
    kind: u32,
    flags: u32,
    hours: i16,
    minutes: i16,
    seconds: i16,
    frames: i16,
}
#[repr(C)]
#[derive(Default)]
struct AudioTimeStamp {
    sample_time: f64,
    host_time: u64,
    rate_scalar: f64,
    word_clock_time: u64,
    smpte_time: SmpteTime,
    flags: u32,
    reserved: u32,
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(
        format: *const StreamDescription,
        callback: unsafe extern "C" fn(*mut c_void, Queue, *mut QueueBuffer),
        user_data: *mut c_void,
        callback_run_loop: *const c_void,
        callback_run_loop_mode: *const c_void,
        flags: u32,
        queue: *mut Queue,
    ) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, size: u32, buffer: *mut *mut QueueBuffer) -> i32;
    fn AudioQueueEnqueueBuffer(
        queue: Queue,
        buffer: *mut QueueBuffer,
        packets: u32,
        descriptions: *const c_void,
    ) -> i32;
    fn AudioQueueStart(queue: Queue, start_time: *const AudioTimeStamp) -> i32;
    fn AudioQueueStop(queue: Queue, immediate: u8) -> i32;
    fn AudioQueueDispose(queue: Queue, immediate: u8) -> i32;
    fn AudioQueueGetCurrentTime(
        queue: Queue,
        timeline: *const c_void,
        stamp: *mut AudioTimeStamp,
        discontinuity: *mut u8,
    ) -> i32;
    fn AudioQueueGetProperty(queue: Queue, property: u32, data: *mut c_void, size: *mut u32)
    -> i32;
}

struct CallbackState {
    available: Mutex<Vec<usize>>,
    closing: AtomicBool,
    invalid_callback: AtomicBool,
}
unsafe extern "C" fn buffer_finished(user_data: *mut c_void, _: Queue, buffer: *mut QueueBuffer) {
    let Some(state) = (unsafe { user_data.cast::<CallbackState>().as_ref() }) else {
        return;
    };
    if state.closing.load(Ordering::Acquire) {
        return;
    }
    let mut available = state
        .available
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if buffer.is_null() || available.len() >= BUFFER_COUNT || available.contains(&(buffer as usize))
    {
        state.invalid_callback.store(true, Ordering::Release);
        return;
    }
    available.push(buffer as usize);
}

pub(super) struct AudioOutput {
    queue: Queue,
    callback: Option<Box<CallbackState>>,
    submitted: u64,
    completed: Cell<u64>,
    started: bool,
}
impl AudioOutput {
    pub(super) fn open() -> Result<Self, String> {
        let mut callback = Box::new(CallbackState {
            available: Mutex::new(Vec::with_capacity(BUFFER_COUNT)),
            closing: AtomicBool::new(false),
            invalid_callback: AtomicBool::new(false),
        });
        let format = StreamDescription {
            sample_rate: 48_000.0,
            format_id: u32::from_be_bytes(*b"lpcm"),
            flags: 1 | 8,
            bytes_per_packet: 8,
            frames_per_packet: 1,
            bytes_per_frame: 8,
            channels: 2,
            bits_per_channel: 32,
            reserved: 0,
        };
        let mut queue = ptr::null_mut();
        let status = unsafe {
            AudioQueueNewOutput(
                &format,
                buffer_finished,
                (&mut *callback as *mut CallbackState).cast(),
                ptr::null(),
                ptr::null(),
                0,
                &mut queue,
            )
        };
        if status != 0 || queue.is_null() {
            return Err(format!("Create native preview sound queue ({status})"));
        }
        let output = Self {
            queue,
            callback: Some(callback),
            submitted: 0,
            completed: Cell::new(0),
            started: false,
        };
        for _ in 0..BUFFER_COUNT {
            let mut buffer = ptr::null_mut();
            let status =
                unsafe { AudioQueueAllocateBuffer(queue, (BUFFER_FRAMES * 8) as u32, &mut buffer) };
            if status != 0 || buffer.is_null() {
                return Err(format!("Allocate native preview sound buffer ({status})"));
            }
            output
                .callback
                .as_ref()
                .unwrap()
                .available
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(buffer as usize);
        }
        Ok(output)
    }

    fn next_buffer(&self, stop: &AtomicBool) -> Result<Option<*mut QueueBuffer>, String> {
        let callback = self
            .callback
            .as_ref()
            .ok_or("Preview sound queue is settled")?;
        let waiting = Instant::now();
        while !stop.load(Ordering::Acquire) {
            if callback.invalid_callback.load(Ordering::Acquire) {
                return Err("The native preview sound queue returned an invalid buffer".into());
            }
            if let Some(buffer) = callback
                .available
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .pop()
            {
                return Ok(Some(buffer as *mut QueueBuffer));
            }
            if waiting.elapsed() > Duration::from_secs(3) {
                return Err("The preview playback device stopped consuming audio".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(None)
    }

    pub(super) fn write(&mut self, pcm: &[f32], stop: &AtomicBool) -> Result<(), String> {
        if pcm.len() % 2 != 0 {
            return Err("Preview PCM is not complete interleaved stereo".into());
        }
        if self.queue.is_null() {
            return Err("Preview sound queue is settled".into());
        }
        let mut offset = 0;
        while offset < pcm.len() && !stop.load(Ordering::Acquire) {
            let Some(buffer) = self.next_buffer(stop)? else {
                break;
            };
            let samples = (pcm.len() - offset).min(BUFFER_FRAMES * 2);
            if unsafe { (*buffer).data.is_null() || ((*buffer).capacity as usize) < samples * 4 } {
                return Err("The native preview sound buffer has an invalid layout".into());
            }
            unsafe {
                ptr::copy_nonoverlapping(
                    pcm.as_ptr().add(offset),
                    (*buffer).data.cast::<f32>(),
                    samples,
                );
                (*buffer).byte_size = (samples * 4) as u32;
            }
            let status = unsafe { AudioQueueEnqueueBuffer(self.queue, buffer, 0, ptr::null()) };
            if status != 0 {
                return Err(format!("Queue preview sound samples ({status})"));
            }
            offset += samples;
            self.submitted += (samples / 2) as u64;
            if !self.started {
                let status = unsafe { AudioQueueStart(self.queue, ptr::null()) };
                if status != 0 {
                    return Err(format!("Start native preview sound ({status})"));
                }
                self.started = true;
            }
        }
        Ok(())
    }

    pub(super) fn played_frames(&self) -> u64 {
        if !self.queue.is_null() && self.started {
            let mut stamp = AudioTimeStamp::default();
            let status = unsafe {
                AudioQueueGetCurrentTime(self.queue, ptr::null(), &mut stamp, ptr::null_mut())
            };
            if status == 0
                && stamp.flags & 1 != 0
                && stamp.sample_time.is_finite()
                && stamp.sample_time >= 0.0
            {
                self.completed.set(
                    self.completed
                        .get()
                        .max((stamp.sample_time as u64).min(self.submitted)),
                );
            }
        }
        self.completed.get()
    }

    pub(super) fn drain(&mut self, stop: &AtomicBool) -> Result<(), String> {
        if self.queue.is_null() || !self.started || stop.load(Ordering::Acquire) {
            return Ok(());
        }
        let status = unsafe { AudioQueueStop(self.queue, 0) };
        if status != 0 {
            return Err(format!("Drain native preview sound ({status})"));
        }
        let waiting = Instant::now();
        while !stop.load(Ordering::Acquire) {
            let mut running = 0u32;
            let mut size = mem::size_of::<u32>() as u32;
            let status = unsafe {
                AudioQueueGetProperty(
                    self.queue,
                    u32::from_be_bytes(*b"aqrn"),
                    (&mut running as *mut u32).cast(),
                    &mut size,
                )
            };
            if status != 0 {
                return Err(format!("Read native preview sound state ({status})"));
            }
            if running == 0 {
                self.completed.set(self.submitted);
                self.started = false;
                return Ok(());
            }
            if waiting.elapsed() > Duration::from_secs(5) {
                return Err("Preview sound did not drain from the playback device".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    pub(super) fn close(&mut self) -> Result<(), String> {
        if self.queue.is_null() {
            return Ok(());
        }
        self.played_frames();
        if let Some(callback) = &self.callback {
            callback.closing.store(true, Ordering::Release);
        }
        unsafe {
            AudioQueueStop(self.queue, 1);
        }
        // Immediate disposal is synchronous and stops callbacks before userdata is released.
        let status = unsafe { AudioQueueDispose(self.queue, 1) };
        if status != 0 {
            return Err(format!("Dispose native preview sound queue ({status})"));
        }
        self.queue = ptr::null_mut();
        self.started = false;
        self.callback.take();
        Ok(())
    }
}
impl Drop for AudioOutput {
    fn drop(&mut self) {
        if self.close().is_err() {
            if let Some(callback) = self.callback.take() {
                mem::forget(callback);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn native_audio_queue_layout_matches_apple_arm64_abi() {
    assert_eq!(mem::size_of::<StreamDescription>(), 40);
    assert_eq!(mem::size_of::<QueueBuffer>(), 56);
    assert_eq!(mem::offset_of!(QueueBuffer, data), 8);
    assert_eq!(mem::offset_of!(QueueBuffer, user_data), 24);
    assert_eq!(mem::offset_of!(QueueBuffer, packet_descriptions), 40);
    assert_eq!(mem::size_of::<AudioTimeStamp>(), 64);
}
