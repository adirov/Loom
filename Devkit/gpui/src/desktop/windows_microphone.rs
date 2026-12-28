use cpal::{
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, SupportedStreamConfig,
    platform::DeviceInner,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use safer_ffi::prelude::*;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};
use windows::{
    Devices::Enumeration::{DeviceClass, DeviceInformation},
    Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus},
    core::{HSTRING, Result},
};
use windows_future::AsyncStatus;

const MOST_RECORDINGS: usize = 8;
const LONGEST_QUEUE: usize = 30;
const LARGEST_QUEUE: usize = 2_880_000;
const LONGEST_TAPE: usize = 4;
const LARGEST_TAPE: usize = 1_536_000;
const OPENING: Duration = Duration::from_secs(5);
const CHECK: Duration = Duration::from_millis(500);
const LISTENING: Duration = Duration::from_millis(10);
const FIRST_SOUND: Duration = Duration::from_secs(10);
const STALLED: Duration = Duration::from_secs(2);
const LONGEST_SEARCH: Duration = Duration::from_secs(5);
const REPLACED: Duration = Duration::from_secs(2);

type Ready = extern "C" fn(u32);

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u32)]
enum End {
    Denied = 1,
    Lost = 2,
    Unavailable = 3,
    Overrun = 4,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomRecorded {
    count: u32,
    end: u32,
    moved: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomMicrophone {
    rate: u32,
    end: u32,
}

#[derive(Default)]
struct Block {
    moved: bool,
    samples: VecDeque<i16>,
}

struct Tape {
    rate: u32,
    samples: Box<[AtomicU32]>,
    written: AtomicUsize,
    read: AtomicUsize,
    full: AtomicBool,
    lost: AtomicBool,
}

#[derive(Default)]
struct Queue {
    rate: u32,
    blocks: VecDeque<Block>,
    last: f32,
    position: f64,
    end: Option<End>,
    opened: bool,
    closed: bool,
}

fn whole(sample: f32) -> i16 {
    (sample * 32_768.).round() as i16
}

impl Tape {
    fn new(rate: u32) -> Arc<Self> {
        let length = (rate as usize * LONGEST_TAPE).clamp(1, LARGEST_TAPE);
        Arc::new(Self {
            rate,
            samples: std::iter::repeat_with(AtomicU32::default).take(length).collect(),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            full: AtomicBool::new(false),
            lost: AtomicBool::new(false),
        })
    }

    fn write<T: Sample>(&self, input: &[T], channels: usize)
    where
        f32: FromSample<T>,
    {
        if channels == 0 || self.full.load(Ordering::Relaxed) {
            return;
        }
        let written = self.written.load(Ordering::Relaxed);
        let space = self.samples.len() - (written - self.read.load(Ordering::Acquire));
        let frames = input.chunks_exact(channels);
        if frames.len() > space {
            self.full.store(true, Ordering::Release);
            return;
        }
        let count = frames.len();
        for (index, frame) in frames.enumerate() {
            let sample = frame.iter().map(|sample| f32::from_sample(*sample)).sum::<f32>() / channels as f32;
            self.samples[(written + index) % self.samples.len()].store(sample.to_bits(), Ordering::Relaxed);
        }
        self.written.store(written + count, Ordering::Release);
    }

    fn take(&self, mut body: impl FnMut(f32)) -> bool {
        let (read, written) = (self.read.load(Ordering::Relaxed), self.written.load(Ordering::Acquire));
        for index in read..written {
            body(f32::from_bits(self.samples[index % self.samples.len()].load(Ordering::Relaxed)));
        }
        self.read.store(written, Ordering::Release);
        written > read
    }
}

impl Queue {
    fn follow(&mut self, rate: u32) {
        if self.rate == 0 {
            self.rate = rate;
        } else if self.blocks.back().is_none_or(|block| !block.moved || !block.samples.is_empty()) {
            self.blocks.push_back(Block { moved: true, ..Default::default() });
        }
        (self.last, self.position) = (0., 1.);
    }

    fn collect(&mut self, tape: &Tape) -> bool {
        let is_full = tape.full.load(Ordering::Acquire);
        if self.blocks.is_empty() {
            self.blocks.push_back(Block::default());
        }
        let held: usize = self.blocks.iter().map(|block| block.samples.len()).sum();
        let (block, step) = (self.blocks.back_mut().filter(|_| !self.closed && self.end.is_none()), f64::from(tape.rate) / f64::from(self.rate));
        let Some(block) = block else { return tape.take(|_| {}) };
        let (rate, before) = (self.rate, block.samples.len());
        let heard = tape.take(|sample| {
            if tape.rate == rate {
                return block.samples.push_back(whole(sample));
            }
            while self.position <= 1. {
                block.samples.push_back(whole(self.last + (sample - self.last) * self.position as f32));
                self.position += step;
            }
            self.position -= 1.;
            self.last = sample;
        });
        if is_full || held + block.samples.len() - before > LARGEST_QUEUE.min(LONGEST_QUEUE * rate as usize) {
            self.end = Some(End::Overrun);
        }
        heard
    }

    fn read(&mut self, output: &mut [i16]) -> LoomRecorded {
        while self.blocks.front().is_some_and(|block| block.samples.is_empty() && !block.moved) {
            self.blocks.pop_front();
        }
        let Some(block) = self.blocks.front_mut() else {
            return LoomRecorded { end: self.end.map_or(0, |end| end as u32), ..Default::default() };
        };
        let (count, moved) = (output.len().min(block.samples.len()), std::mem::take(&mut block.moved));
        for (value, sample) in output.iter_mut().zip(block.samples.drain(..count)) {
            *value = sample;
        }
        LoomRecorded { count: count as u32, end: 0, moved }
    }
}

fn is_stalled(heard: Option<Instant>, opened: Instant) -> bool {
    heard.map_or(opened.elapsed() > FIRST_SOUND, |heard| heard.elapsed() > STALLED)
}

struct Recording {
    id: u32,
    ready: Ready,
    queue: Mutex<Queue>,
    changed: Condvar,
    worker: OnceLock<Thread>,
}

type Opened<I> = (<I as Inputs>::Device, <I as Inputs>::Stream, Arc<Tape>);

enum Next<I: Inputs> {
    Closed,
    Opened(Opened<I>),
    Lost { was_heard: bool },
    End(End),
}

trait Inputs {
    type Device;
    type Stream;

    fn is_denied(&self) -> bool;
    fn find(&self, endpoint: &str) -> Option<Self::Device>;
    fn is_same(&self, first: &Self::Device, second: &Self::Device) -> bool;
    fn open(&self, device: &Self::Device) -> Option<(Self::Stream, Arc<Tape>)>;
}

struct Cards;

static RECORDINGS: LazyLock<Mutex<HashMap<u32, Arc<Recording>>>> = LazyLock::new(Mutex::default);

fn name_of(endpoint: &str, class: DeviceClass) -> Result<Option<String>> {
    let endpoint = endpoint.to_lowercase();
    let (search, started) = (DeviceInformation::FindAllAsyncDeviceClass(class)?, Instant::now());
    while search.Status()? == AsyncStatus::Started && started.elapsed() < LONGEST_SEARCH {
        thread::sleep(Duration::from_millis(5));
    }
    for device in search.GetResults()? {
        if device.Id()?.to_string().to_lowercase().contains(&endpoint) {
            return Ok(Some(device.Name()?.to_string()));
        }
    }
    Ok(None)
}

fn only<T>(mut found: impl Iterator<Item = T>) -> Option<T> {
    found.next().filter(|_| found.next().is_none())
}

impl Inputs for Cards {
    type Device = Device;
    type Stream = Stream;

    fn is_denied(&self) -> bool {
        let access = AppCapability::Create(&HSTRING::from("microphone")).and_then(|it| it.CheckAccess());
        access.is_ok_and(|access| matches!(access, AppCapabilityAccessStatus::DeniedBySystem | AppCapabilityAccessStatus::DeniedByUser))
    }

    fn find(&self, endpoint: &str) -> Option<Device> {
        let host = cpal::default_host();
        if endpoint.is_empty() {
            return host.default_input_device();
        }
        let name = name_of(endpoint, DeviceClass::AudioCapture).ok()??;
        only(host.input_devices().ok()?.filter(|device| device.name().is_ok_and(|it| it == name)))
    }

    fn is_same(&self, first: &Device, second: &Device) -> bool {
        let (DeviceInner::Wasapi(first), DeviceInner::Wasapi(second)) = (first.as_inner(), second.as_inner());
        first == second
    }

    fn open(&self, device: &Device) -> Option<(Stream, Arc<Tape>)> {
        record(device, &device.default_input_config().ok()?)
    }
}

fn build<T: SizedSample>(device: &Device, format: &SupportedStreamConfig, tape: &Arc<Tape>) -> Option<Stream>
where
    f32: FromSample<T>,
{
    let (config, worker) = (format.config(), thread::current());
    let (channels, writer, failed, waiting) = (usize::from(config.channels), tape.clone(), tape.clone(), worker.clone());
    let heard = move |input: &[T], _: &cpal::InputCallbackInfo| {
        writer.write(input, channels);
        worker.unpark();
    };
    let lost = move |_| {
        failed.lost.store(true, Ordering::Release);
        waiting.unpark();
    };
    device.build_input_stream(&config, heard, lost, None).ok()
}

fn record(device: &Device, format: &SupportedStreamConfig) -> Option<(Stream, Arc<Tape>)> {
    let tape = Tape::new(Some(format.sample_rate().0).filter(|rate| *rate > 0)?);
    let stream = match format.sample_format() {
        SampleFormat::F32 => build::<f32>(device, format, &tape),
        SampleFormat::I16 => build::<i16>(device, format, &tape),
        SampleFormat::U16 => build::<u16>(device, format, &tape),
        SampleFormat::I32 => build::<i32>(device, format, &tape),
        SampleFormat::U8 => build::<u8>(device, format, &tape),
        _ => None,
    }?;
    stream.play().ok()?;
    Some((stream, tape))
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recording {
    fn new(id: u32, ready: Ready) -> Arc<Self> {
        Arc::new(Self { id, ready, queue: Mutex::default(), changed: Condvar::new(), worker: OnceLock::new() })
    }

    fn change(&self, body: impl FnOnce(&mut Queue)) {
        body(&mut lock(&self.queue));
        self.changed.notify_all();
    }

    fn close(&self) {
        self.change(|queue| (queue.closed, queue.blocks) = (true, VecDeque::new()));
        self.worker.get().inspect(|worker| worker.unpark());
    }

    fn is_closed(&self) -> bool {
        lock(&self.queue).closed
    }

    fn collect(&self, tape: &Tape) -> bool {
        let mut queue = lock(&self.queue);
        let heard = queue.collect(tape);
        let is_closed = queue.closed;
        drop(queue);
        if heard && !is_closed {
            (self.ready)(self.id);
        }
        heard
    }

    fn replaced<I: Inputs>(&self, inputs: &I, endpoint: &str, lost: &I::Device, was_heard: bool) -> Next<I> {
        let started = Instant::now();
        while started.elapsed() < REPLACED {
            if inputs.is_denied() {
                return Next::End(End::Denied);
            }
            let is_back = was_heard && started.elapsed() >= CHECK;
            let found = inputs.find(endpoint).filter(|device| !self.is_closed() && (is_back || !inputs.is_same(device, lost)));
            if let Some(next) = found.and_then(|device| inputs.open(&device).map(|(stream, tape)| (device, stream, tape))) {
                return Next::Opened(next);
            }
            let paused = Instant::now();
            while let Some(left) = CHECK.checked_sub(paused.elapsed()) {
                if self.is_closed() {
                    return Next::Closed;
                }
                thread::park_timeout(left);
            }
        }
        Next::End(End::Lost)
    }

    fn hear<I: Inputs>(&self, inputs: &I, endpoint: &str, device: &I::Device, tape: &Tape) -> Next<I> {
        let (opened, mut checked, mut heard) = (Instant::now(), Instant::now(), None);
        let mut starting: Option<Opened<I>> = None;
        loop {
            let is_lost = tape.lost.load(Ordering::Acquire);
            if self.collect(tape) {
                heard = Some(Instant::now());
            }
            let (closed, end) = {
                let queue = lock(&self.queue);
                (queue.closed, queue.end)
            };
            if closed {
                return Next::Closed;
            }
            if let Some(end) = end {
                return Next::End(end);
            }
            starting = starting.filter(|(_, _, tape)| !tape.lost.load(Ordering::Acquire));
            if let Some(next) = starting.take_if(|(_, _, tape)| tape.written.load(Ordering::Acquire) > 0) {
                return Next::Opened(next);
            }
            let is_lost = is_lost || is_stalled(heard, opened);
            if is_lost || checked.elapsed() >= CHECK {
                checked = Instant::now();
                if inputs.is_denied() {
                    return Next::End(End::Denied);
                }
                if is_lost {
                    return Next::Lost { was_heard: heard.is_some() };
                }
                if endpoint.is_empty()
                    && let Some(current) = inputs.find("")
                    && starting.as_ref().is_none_or(|(next, ..)| !inputs.is_same(&current, next))
                {
                    let other = Some(current).filter(|current| !self.is_closed() && !inputs.is_same(current, device));
                    starting = other.and_then(|current| {
                        let is_open = AtomicBool::new(false);
                        thread::scope(|scope| {
                            let listener = scope.spawn(|| {
                                while !is_open.load(Ordering::Acquire) {
                                    if self.collect(tape) {
                                        heard = Some(Instant::now());
                                    }
                                    thread::park_timeout(LISTENING);
                                }
                            });
                            let next = inputs.open(&current).map(|(stream, tape)| (current, stream, tape));
                            is_open.store(true, Ordering::Release);
                            listener.thread().unpark();
                            next
                        })
                    });
                }
            }
            thread::park_timeout(CHECK);
        }
    }

    fn listen<I: Inputs>(&self, inputs: &I, endpoint: &str) -> Next<I> {
        if inputs.is_denied() {
            return Next::End(End::Denied);
        }
        let Some(device) = inputs.find(endpoint) else { return Next::End(End::Unavailable) };
        if self.is_closed() {
            return Next::Closed;
        }
        let Some((stream, tape)) = inputs.open(&device) else {
            return Next::End(if inputs.is_denied() { End::Denied } else { End::Unavailable });
        };
        let mut opened = (device, stream, tape);
        loop {
            let (device, stream, tape) = opened;
            self.change(|queue| {
                queue.follow(tape.rate);
                queue.opened = true;
            });
            let next = self.hear(inputs, endpoint, &device, &tape);
            drop(stream);
            self.collect(&tape);
            let next = match next {
                Next::Lost { was_heard } => self.replaced(inputs, endpoint, &device, was_heard),
                next => next,
            };
            let Next::Opened(next) = next else { return next };
            opened = next;
        }
    }

    fn run(&self, inputs: &impl Inputs, endpoint: &str) {
        self.worker.get_or_init(thread::current);
        if let Next::End(end) = self.listen(inputs, endpoint) {
            self.change(|queue| queue.end = Some(end));
            if lock(&self.queue).opened {
                (self.ready)(self.id);
            }
        }
    }
}

fn admit(recordings: &mut HashMap<u32, Arc<Recording>>, recording: &Arc<Recording>) -> bool {
    let fits = recordings.len() < MOST_RECORDINGS;
    if fits {
        recordings.insert(recording.id, recording.clone());
    }
    fits
}

#[ffi_export]
pub fn loom_microphone_open(id: u32, endpoint: char_p::Ref<'_>, ready: Ready) -> LoomMicrophone {
    let (recording, endpoint) = (Recording::new(id, ready), endpoint.to_str().to_owned());
    if !admit(&mut lock(&RECORDINGS), &recording) {
        return LoomMicrophone { rate: 0, end: End::Unavailable as u32 };
    }
    let shared = recording.clone();
    if thread::Builder::new().name("microphone".into()).spawn(move || shared.run(&Cards, &endpoint)).is_err() {
        lock(&RECORDINGS).remove(&id);
        return LoomMicrophone { rate: 0, end: End::Unavailable as u32 };
    }
    let waiting = |queue: &mut Queue| !queue.opened && queue.end.is_none();
    let (queue, _) = recording.changed.wait_timeout_while(lock(&recording.queue), OPENING, waiting).unwrap_or_else(PoisonError::into_inner);
    let end = queue.end.filter(|_| !queue.opened).or((!queue.opened).then_some(End::Unavailable));
    if let Some(end) = end {
        drop(queue);
        loom_microphone_close(id);
        return LoomMicrophone { rate: 0, end: end as u32 };
    }
    let rate = queue.rate;
    drop(queue);
    ready(id);
    LoomMicrophone { rate, end: 0 }
}

#[ffi_export]
pub fn loom_microphone_read(id: u32, mut samples: c_slice::Mut<'_, i16>) -> LoomRecorded {
    let recording = lock(&RECORDINGS).get(&id).cloned();
    recording.map_or_else(LoomRecorded::default, |recording| lock(&recording.queue).read(&mut samples))
}

#[ffi_export]
pub fn loom_microphone_close(id: u32) {
    let recording = lock(&RECORDINGS).remove(&id);
    if let Some(recording) = recording {
        recording.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static CALLS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

    extern "C" fn ready(id: u32) {
        lock(&CALLS).push(id);
    }

    fn calls(id: u32) -> usize {
        lock(&CALLS).iter().filter(|call| **call == id).count()
    }

    fn queue(rate: u32) -> Queue {
        let mut queue = Queue::default();
        queue.follow(rate);
        queue
    }

    fn write<T: SizedSample>(queue: &mut Queue, input: &[T], channels: usize, rate: u32)
    where
        f32: FromSample<T>,
    {
        let tape = Tape::new(rate);
        tape.write(input, channels);
        assert!(queue.collect(&tape));
    }

    fn drain(queue: &mut Queue, size: usize) -> Vec<(bool, Vec<i16>)> {
        let mut parts = Vec::new();
        loop {
            let mut output = vec![9; size];
            let read = queue.read(&mut output);
            if read.count == 0 && !read.moved {
                return parts;
            }
            output.truncate(read.count as usize);
            parts.push((read.moved, output));
        }
    }

    #[test]
    fn channels_become_one_and_the_order_stays() {
        let mut queue = queue(48_000);
        write(&mut queue, &[0.25f32, 0.75, 0.5, 0.], 2, 48_000);
        write(&mut queue, &[-1f32, -0.5], 2, 48_000);
        assert_eq!(drain(&mut queue, 2), [(false, vec![16_384, 8_192]), (false, vec![-24_576])]);
    }

    #[test]
    fn loud_sound_is_limited_and_whole_numbers_stay_the_same() {
        let mut queue = queue(16_000);
        write(&mut queue, &[i16::MIN, -1, 0, 12_345, i16::MAX], 1, 16_000);
        write(&mut queue, &[-2f32, 2.], 1, 16_000);
        assert_eq!(drain(&mut queue, 8), [(false, vec![i16::MIN, -1, 0, 12_345, i16::MAX, i16::MIN, i16::MAX])]);
    }

    #[test]
    fn another_device_is_announced_and_keeps_the_first_rate() {
        for (rate, size) in [(16_000, 160), (44_100, 441), (96_000, 960)] {
            let mut queue = queue(48_000);
            write(&mut queue, &[0.5f32], 1, 48_000);
            queue.follow(rate);
            for _ in 0..100 {
                write(&mut queue, &vec![0.25f32; size], 1, rate);
            }
            let parts = drain(&mut queue, 1 << 20);
            assert_eq!((parts.len(), &parts[0], parts[1].0), (2, &(false, vec![16_384]), true));
            assert!(parts[1].1.len().abs_diff(48_000) <= 3, "{rate}: {}", parts[1].1.len());
            assert!(parts[1].1[6..].iter().all(|sample| *sample == 8_192));
        }
    }

    #[test]
    fn another_rate_interpolates_across_buffers() {
        let mut queue = queue(48_000);
        queue.follow(24_000);
        write(&mut queue, &[0.1f32, 0.2], 1, 24_000);
        write(&mut queue, &[0.3f32], 1, 24_000);
        let expected = [0.1f32, 0.15, 0.2, 0.25, 0.3].map(whole).to_vec();
        assert_eq!(drain(&mut queue, 16), [(true, expected)]);
    }

    #[test]
    fn a_silent_new_device_is_announced_before_its_sound() {
        let mut queue = queue(48_000);
        queue.follow(48_000);
        assert_eq!(drain(&mut queue, 4), [(true, vec![])]);
        write(&mut queue, &[0f32], 1, 48_000);
        assert_eq!(drain(&mut queue, 4), [(false, vec![0])]);
    }

    #[test]
    fn the_end_comes_after_the_last_sample() {
        let mut queue = queue(48_000);
        write(&mut queue, &[0.5f32], 1, 48_000);
        queue.end = Some(End::Lost);
        let mut output = [0; 4];
        assert_eq!(queue.read(&mut output), LoomRecorded { count: 1, end: 0, moved: false });
        assert_eq!(queue.read(&mut output), LoomRecorded { count: 0, end: End::Lost as u32, moved: false });
    }

    #[test]
    fn a_reader_that_never_comes_ends_the_recording() {
        let (mut queue, second) = (queue(8_000), vec![0f32; 8_000]);
        for _ in 0..40 {
            write(&mut queue, &second, 1, 8_000);
        }
        assert_eq!(queue.end, Some(End::Overrun));
        assert_eq!(drain(&mut queue, 1 << 20)[0].1.len(), 31 * 8_000);
    }

    #[test]
    fn a_silent_line_is_lost_sooner_than_a_slow_start() {
        let past = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds)).unwrap();
        assert!(!is_stalled(None, past(5)) && is_stalled(None, past(11)));
        assert!(!is_stalled(Some(past(1)), past(60)) && is_stalled(Some(past(3)), past(60)));
    }

    #[test]
    fn a_fast_device_waits_in_no_more_memory_than_a_common_one() {
        assert_eq!([48_000, 384_000, u32::MAX].map(|rate| Tape::new(rate).samples.len()), [192_000, LARGEST_TAPE, LARGEST_TAPE]);
        let (mut queue, second) = (queue(768_000), vec![0f32; 768_000]);
        for _ in 0..6 {
            let tape = Tape::new(768_000);
            tape.write(&second, 1);
            queue.collect(&tape);
        }
        assert_eq!(drain(&mut queue, 1 << 23)[0].1.len(), 4 * 768_000);
    }

    #[test]
    fn a_device_that_keeps_changing_without_a_sound_is_announced_once() {
        let mut queue = queue(48_000);
        for _ in 0..1_000 {
            queue.follow(44_100);
        }
        assert_eq!(queue.blocks.len(), 1);
        write(&mut queue, &[0.5f32], 1, 48_000);
        queue.follow(48_000);
        assert_eq!(drain(&mut queue, 4), [(true, vec![16_384]), (true, vec![])]);
    }

    #[test]
    fn a_full_tape_ends_the_recording_after_the_sound_before_the_gap() {
        let (mut queue, tape) = (queue(10), Tape::new(10));
        tape.write(&[0.25f32; 30], 1);
        tape.write(&[0.5f32; 11], 1);
        tape.write(&[0.5f32; 1], 1);
        assert!(queue.collect(&tape));
        tape.write(&[0.5f32; 1], 1);
        assert!(!queue.collect(&tape));
        assert_eq!((drain(&mut queue, 64), queue.end), (vec![(false, vec![8_192; 30])], Some(End::Overrun)));
    }

    #[test]
    fn a_tape_keeps_the_order_while_both_sides_run() {
        const COUNT: usize = 300_000;
        let tape = Tape::new(250);
        let writer = tape.clone();
        let device = thread::spawn(move || {
            let (mut next, mut size) = (0, 1);
            while next < COUNT {
                size = size * 5 % 499;
                let input: Vec<f32> = (next..COUNT.min(next + size)).map(|value| value as f32).collect();
                while writer.samples.len() - (writer.written.load(Ordering::SeqCst) - writer.read.load(Ordering::SeqCst)) < input.len() {
                    thread::yield_now();
                }
                writer.write(&input, 1);
                next += input.len();
            }
        });
        let mut heard = 0;
        while heard < COUNT {
            let is_heard = tape.take(|sample| {
                assert_eq!(sample, heard as f32);
                heard += 1;
            });
            if !is_heard {
                assert!(!device.is_finished() || tape.written.load(Ordering::SeqCst) == COUNT);
                thread::yield_now();
            }
        }
        device.join().unwrap();
        assert!(!tape.take(|_| {}) && !tape.full.load(Ordering::SeqCst));
    }

    #[test]
    fn a_ninth_recording_waits_for_a_place() {
        let mut recordings = HashMap::new();
        assert!((0..8).all(|id| admit(&mut recordings, &Recording::new(id, ready))));
        assert!(!admit(&mut recordings, &Recording::new(8, ready)));
        assert!(recordings.remove(&3).is_some() && admit(&mut recordings, &Recording::new(8, ready)));
    }

    #[test]
    fn two_devices_with_one_name_are_not_guessed() {
        assert_eq!([only([1].into_iter()), only([1, 2].into_iter()), only([].into_iter())], [Some(1), None, None]);
    }

    #[test]
    fn an_unknown_device_fails_at_once_and_closing_is_harmless() {
        let started = Instant::now();
        let opened = loom_microphone_open(7, c"{0.0.1.00000000}.{none}".into(), ready);
        assert!(opened.rate == 0 && [End::Denied as u32, End::Unavailable as u32].contains(&opened.end), "{opened:?}");
        assert!(started.elapsed() < OPENING);
        loom_microphone_close(7);
        assert_eq!(loom_microphone_read(7, (&mut [0i16; 8][..]).into()), LoomRecorded::default());
        assert_eq!(calls(7), 0);
    }

    fn measure(recording: &Recording, time: Duration, tape: Option<&Tape>) -> (f64, i32) {
        let (started, mut length, mut peak, mut output) = (Instant::now(), 0., 0, vec![0i16; 4_800]);
        while started.elapsed() < time {
            tape.inspect(|tape| {
                recording.collect(tape);
            });
            let read = lock(&recording.queue).read(&mut output);
            assert_eq!(read.end, 0, "{read:?}");
            if read.count == 0 {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            length += f64::from(read.count) / f64::from(lock(&recording.queue).rate);
            peak = output[..read.count as usize].iter().fold(peak, |peak, sample| peak.max(i32::from(*sample).abs()));
        }
        (length, peak)
    }

    #[derive(Default)]
    struct Desk {
        denied: AtomicBool,
        default: AtomicU32,
        chosen: AtomicU32,
        refusals: AtomicU32,
        failures: AtomicU32,
        silences: AtomicU32,
        meanwhile: AtomicUsize,
        opened: Mutex<Vec<(u32, Arc<Tape>)>>,
    }

    impl Desk {
        fn unplug(&self, recording: &Recording) {
            lock(&self.opened).last().unwrap().1.lost.store(true, Ordering::SeqCst);
            recording.worker.get().unwrap().unpark();
        }

        fn refuses(&self, count: &AtomicU32) -> bool {
            let refuses = count.load(Ordering::SeqCst) > 0 && count.fetch_sub(1, Ordering::SeqCst) > 0;
            if refuses && let Some((_, old)) = lock(&self.opened).last().filter(|(_, old)| !old.lost.load(Ordering::SeqCst)) {
                old.write(&[0.5f32], 1);
                until(|| old.read.load(Ordering::SeqCst) == old.written.load(Ordering::SeqCst));
                self.meanwhile.fetch_add(1, Ordering::SeqCst);
            }
            refuses
        }
    }

    struct Line(Arc<Tape>);

    impl Drop for Line {
        fn drop(&mut self) {
            self.0.write(&[-1f32], 1);
        }
    }

    impl Inputs for Desk {
        type Device = u32;
        type Stream = Line;

        fn is_denied(&self) -> bool {
            self.denied.load(Ordering::SeqCst)
        }

        fn find(&self, endpoint: &str) -> Option<u32> {
            let device = if endpoint.is_empty() { &self.default } else { &self.chosen };
            Some(device.load(Ordering::SeqCst)).filter(|device| *device > 0)
        }

        fn is_same(&self, first: &u32, second: &u32) -> bool {
            first == second
        }

        fn open(&self, device: &u32) -> Option<(Line, Arc<Tape>)> {
            let tape = Tape::new(8_000);
            if self.refuses(&self.refusals) {
                return None;
            }
            if self.refuses(&self.failures) {
                tape.lost.store(true, Ordering::SeqCst);
                return Some((Line(tape.clone()), tape));
            }
            if self.refuses(&self.silences) {
                return Some((Line(tape.clone()), tape));
            }
            tape.write(&[*device as f32 / 8.], 1);
            thread::current().unpark();
            lock(&self.opened).push((*device, tape.clone()));
            Some((Line(tape.clone()), tape))
        }
    }

    fn until(mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < OPENING);
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn follow(endpoint: &'static str, devices: usize, change: impl FnOnce(&Desk, &Recording)) -> (Vec<u32>, Vec<(bool, Vec<i16>)>, Option<End>) {
        let desk = Arc::new(Desk { default: 1.into(), chosen: 2.into(), ..Default::default() });
        static LAST: AtomicU32 = AtomicU32::new(100);
        let id = LAST.fetch_add(1, Ordering::SeqCst);
        let recording = Recording::new(id, ready);
        let (shared, lines) = (recording.clone(), desk.clone());
        let thread = thread::spawn(move || shared.run(&*lines, endpoint));
        let is_heard = |count| {
            let is_open = lock(&desk.opened).len() == count;
            is_open && lock(&recording.queue).blocks.back().is_some_and(|block| !block.samples.is_empty())
        };
        until(|| is_heard(1));
        change(&desk, &recording);
        let mut parts = Vec::new();
        if devices > 0 {
            until(|| lock(&recording.queue).blocks.len() == devices && is_heard(devices));
            parts = drain(&mut lock(&recording.queue), 8);
            recording.close();
        }
        thread.join().unwrap();
        assert_eq!(calls(id), desk.meanwhile.load(Ordering::SeqCst) + if devices > 0 { 2 * devices - 1 } else { 3 });
        let mut queue = lock(&recording.queue);
        parts.extend(drain(&mut queue, 8));
        let opened = lock(&desk.opened).iter().map(|(device, _)| *device).collect();
        (opened, parts, queue.end)
    }

    #[test]
    fn a_new_default_device_takes_over_only_when_none_was_chosen() {
        let started = Instant::now();
        let (opened, parts, end) = follow("", 2, |desk, _| desk.default.store(3, Ordering::SeqCst));
        assert!(started.elapsed() < STALLED);
        assert_eq!((opened, end), (vec![1, 3], None));
        assert_eq!(parts, [(false, vec![4_096, i16::MIN]), (true, vec![12_288])]);
        let (opened, parts, end) = follow("chosen", 1, |desk, _| {
            desk.default.store(3, Ordering::SeqCst);
            thread::sleep(CHECK * 3);
        });
        assert_eq!((opened, parts, end), (vec![2], vec![(false, vec![8_192])], None));
    }

    #[test]
    fn an_unplugged_device_is_replaced_or_ends_the_recording() {
        let unplug = |desk: &Desk, recording: &Recording, default| {
            desk.default.store(default, Ordering::SeqCst);
            desk.chosen.store(0, Ordering::SeqCst);
            desk.unplug(recording);
        };
        let started = Instant::now();
        let (opened, _, end) = follow("", 2, |desk, recording| unplug(desk, recording, 3));
        assert!(started.elapsed() < STALLED);
        assert_eq!((opened, end), (vec![1, 3], None));
        for (endpoint, default, sound) in [("", 0, 4_096), ("chosen", 3, 8_192)] {
            let (opened, parts, end) = follow(endpoint, 0, |desk, recording| unplug(desk, recording, default));
            assert_eq!((opened.len(), parts, end), (1, vec![(false, vec![sound, i16::MIN])], Some(End::Lost)));
        }
    }

    #[test]
    fn the_old_device_goes_on_until_the_new_one_is_heard() {
        let started = Instant::now();
        let (opened, parts, end) = follow("", 2, |desk, _| {
            desk.refusals.store(1, Ordering::SeqCst);
            desk.failures.store(1, Ordering::SeqCst);
            desk.default.store(3, Ordering::SeqCst);
        });
        assert!(started.elapsed() < STALLED + CHECK * 2);
        assert_eq!((opened, end), (vec![1, 3], None));
        assert_eq!(parts, [(false, vec![4_096, 16_384, 16_384, i16::MIN]), (true, vec![12_288])]);
    }

    #[test]
    fn a_new_device_without_a_sound_changes_nothing() {
        let (opened, parts, end) = follow("", 1, |desk, _| {
            desk.silences.store(1, Ordering::SeqCst);
            desk.default.store(3, Ordering::SeqCst);
            until(|| desk.silences.load(Ordering::SeqCst) == 0);
            desk.default.store(1, Ordering::SeqCst);
            thread::sleep(CHECK * 3);
        });
        assert_eq!((opened, parts, end), (vec![1], vec![(false, vec![4_096, 16_384])], None));
    }

    #[test]
    fn a_replacement_that_refuses_is_tried_again_for_two_seconds() {
        for (refusals, devices, expected) in [(1, 2, (vec![1, 3], None)), (u32::MAX, 0, (vec![1], Some(End::Lost)))] {
            let (opened, _, end) = follow("", devices, |desk, recording| {
                desk.refusals.store(refusals, Ordering::SeqCst);
                desk.default.store(3, Ordering::SeqCst);
                desk.unplug(recording);
            });
            assert_eq!((opened, end), expected);
        }
    }

    #[test]
    fn access_that_is_taken_away_ends_the_wait_for_a_device() {
        for is_unplugged in [false, true] {
            let (opened, _, end) = follow("", 0, |desk, recording| {
                desk.refusals.store(u32::MAX, Ordering::SeqCst);
                desk.default.store(3, Ordering::SeqCst);
                if is_unplugged {
                    desk.unplug(recording);
                }
                until(|| desk.refusals.load(Ordering::SeqCst) < u32::MAX);
                desk.denied.store(true, Ordering::SeqCst);
            });
            assert_eq!((opened, end), (vec![1], Some(End::Denied)));
        }
    }

    #[test]
    fn closing_ends_the_wait_for_a_device() {
        for is_unplugged in [false, true] {
            let desk = Arc::new(Desk { default: 1.into(), ..Default::default() });
            let recording = Recording::new(24, ready);
            let (shared, lines) = (recording.clone(), desk.clone());
            let thread = thread::spawn(move || shared.run(&*lines, ""));
            until(|| lock(&recording.queue).blocks.front().is_some_and(|block| !block.samples.is_empty()));
            desk.refusals.store(u32::MAX, Ordering::SeqCst);
            desk.default.store(3, Ordering::SeqCst);
            if is_unplugged {
                desk.unplug(&recording);
            }
            until(|| desk.refusals.load(Ordering::SeqCst) < u32::MAX);
            recording.close();
            thread.join().unwrap();
            assert_eq!((lock(&desk.opened).len(), lock(&recording.queue).end), (1, None));
        }
    }

    #[test]
    fn a_device_that_comes_back_goes_on() {
        let started = Instant::now();
        let (opened, parts, end) = follow("chosen", 2, |desk, recording| desk.unplug(recording));
        assert!(started.elapsed() < STALLED);
        assert_eq!((opened, parts.len(), end), (vec![2, 2], 2, None));
    }

    #[test]
    fn a_recording_that_is_closed_first_never_opens_the_device() {
        let (recording, desk) = (Recording::new(22, ready), Desk { default: 1.into(), ..Default::default() });
        recording.close();
        recording.run(&desk, "");
        assert!(lock(&desk.opened).is_empty() && !lock(&recording.queue).opened);
    }

    #[test]
    fn closing_wakes_the_recording_and_drops_its_sound() {
        let recording = Recording::new(23, ready);
        recording.worker.get_or_init(thread::current);
        let tape = Tape::new(8_000);
        tape.write(&[0.5f32; 100], 1);
        recording.change(|queue| queue.follow(8_000));
        assert!(recording.collect(&tape) && lock(&recording.queue).blocks[0].samples.len() == 100);
        recording.close();
        let closed = Instant::now();
        thread::park_timeout(OPENING * 4);
        assert!(closed.elapsed() < OPENING);
        assert_eq!(calls(23), 1);
        tape.write(&[0.5f32; 100], 1);
        assert!(recording.collect(&tape));
        assert!(drain(&mut lock(&recording.queue), 8).is_empty());
        assert_eq!(calls(23), 1);
    }

    #[test]
    fn access_that_is_taken_away_ends_the_recording() {
        let started = Instant::now();
        let (opened, parts, end) = follow("", 0, |desk, _| desk.denied.store(true, Ordering::SeqCst));
        assert!(started.elapsed() < STALLED);
        assert_eq!((opened, parts, end), (vec![1], vec![(false, vec![4_096, i16::MIN])], Some(End::Denied)));
        let recording = Recording::new(21, ready);
        recording.run(&Desk { denied: true.into(), default: 1.into(), ..Default::default() }, "");
        let queue = lock(&recording.queue);
        assert_eq!((queue.end, queue.opened, calls(21)), (Some(End::Denied), false, 0));
    }

    #[test]
    #[ignore = "plays a very quiet tone on the default output"]
    fn ten_seconds_of_the_computers_own_sound_are_recorded() {
        let device = cpal::default_host().default_output_device().unwrap();
        let format = device.default_output_config().unwrap();
        let (config, mut phase) = (format.config(), 0f32);
        let (channels, step) = (usize::from(config.channels), 440. * std::f32::consts::TAU / config.sample_rate.0 as f32);
        let tone = move |output: &mut [f32], _: &cpal::OutputCallbackInfo| {
            for frame in output.chunks_mut(channels) {
                phase = (phase + step) % std::f32::consts::TAU;
                frame.fill(phase.sin() * 0.002);
            }
        };
        let player = device.build_output_stream(&config, tone, |_| {}, None).unwrap();
        player.play().unwrap();
        thread::sleep(Duration::from_millis(500));
        let recording = Recording::new(1, ready);
        recording.change(|queue| queue.follow(format.sample_rate().0));
        let (_stream, tape) = record(&device, &format).unwrap();
        let (length, peak) = measure(&recording, Duration::from_secs(10), Some(&tape));
        println!("{length:.3} s, peak {peak}, {format:?}");
        assert!((length - 10.).abs() < 0.2 && peak > 30);
        let names: Vec<_> = cpal::default_host().output_devices().unwrap().map(|device| device.name().unwrap()).collect();
        let search = DeviceInformation::FindAllAsyncDeviceClass(DeviceClass::AudioRender).unwrap();
        thread::sleep(Duration::from_secs(1));
        let found = search.GetResults().unwrap();
        assert!(found.Size().unwrap() > 0);
        for device in found {
            let (id, name) = (device.Id().unwrap().to_string(), device.Name().unwrap().to_string());
            let endpoint = id.split('#').find(|part| part.starts_with("{0.0.0.")).or_else(|| id.split('#').nth(2)).unwrap();
            assert_eq!(name_of(endpoint, DeviceClass::AudioRender).unwrap(), Some(name.clone()));
            assert!(names.contains(&name), "{name} isn't in {names:?}");
        }
    }

    #[test]
    #[ignore = "needs a microphone"]
    fn ten_seconds_of_a_microphone_are_recorded() {
        let opened = loom_microphone_open(9, c"".into(), ready);
        assert_eq!(opened.end, 0);
        let recording = lock(&RECORDINGS).get(&9).cloned().unwrap();
        while lock(&recording.queue).blocks.iter().all(|block| block.samples.is_empty()) {
            assert_eq!(lock(&recording.queue).end, None);
            thread::sleep(Duration::from_millis(10));
        }
        let (length, peak) = measure(&recording, Duration::from_secs(10), None);
        loom_microphone_close(9);
        println!("{length:.3} s, peak {peak}, {opened:?}");
        assert!((length - 10.).abs() < 0.3 && peak > 0);
    }

    #[test]
    fn a_buffer_without_channels_is_ignored() {
        let (mut queue, tape) = (queue(48_000), Tape::new(48_000));
        tape.write(&[0.5f32, -0.5], 0);
        assert!(!queue.collect(&tape));
        assert_eq!(drain(&mut queue, 4), []);
    }
}
