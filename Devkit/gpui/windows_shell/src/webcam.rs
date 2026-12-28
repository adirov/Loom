use std::{
    ffi::c_void,
    mem::{ManuallyDrop, replace},
    ptr::{copy_nonoverlapping, null_mut},
    slice,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, E_UNEXPECTED, S_FALSE, S_OK},
        Media::{
            DirectShow::{
                ALLOCATOR_PROPERTIES, FILTER_INFO, FILTER_STATE, IBaseFilter, IBaseFilter_Impl, ICreateDevEnum, IEnumMediaTypes, IEnumPins,
                IEnumPins_Impl, IFilterGraph, IGraphBuilder, IMediaControl, IMediaFilter_Impl, IMediaSample, IMemAllocator, IMemInputPin,
                IMemInputPin_Impl, IPin, IPin_Impl, PIN_DIRECTION, PIN_INFO, PINDIR_INPUT, PINDIR_OUTPUT, State_Paused, State_Running,
                State_Stopped, VFW_E_ALREADY_CONNECTED, VFW_E_NO_ALLOCATOR, VFW_E_NOT_CONNECTED, VFW_E_NOT_FOUND, VFW_E_TYPE_NOT_ACCEPTED,
            },
            IReferenceClock,
            MediaFoundation::{
                AM_MEDIA_TYPE, CLSID_FilterGraph, CLSID_SystemDeviceEnum, CLSID_VideoInputDeviceCategory, FORMAT_VideoInfo, FORMAT_VideoInfo2,
                MEDIASUBTYPE_ARGB32, MEDIASUBTYPE_IYUV, MEDIASUBTYPE_NV12, MEDIASUBTYPE_RGB24, MEDIASUBTYPE_RGB32, MEDIASUBTYPE_YUY2,
                MEDIASUBTYPE_YV12, MEDIATYPE_Video, VIDEOINFOHEADER, VIDEOINFOHEADER2,
            },
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemAlloc, CoTaskMemFree, IMoniker, IPersist_Impl, StructuredStorage::IPropertyBag},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Variant::VARIANT,
        },
    },
    core::{BOOL, BSTR, ComObject, GUID, HRESULT, Interface, OutRef, PCWSTR, PWSTR, Ref, Result, Weak, implement, w},
};

const MEDIASUBTYPE_I420: GUID = GUID::from_u128(0x30323449_0000_0010_8000_00aa00389b71);

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Packing {
    Nv12,
    I420,
    Yv12,
    Yuy2,
    Rgb { size: usize, is_upward: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    width: usize,
    height: usize,
    packing: Packing,
}

impl Shape {
    fn new(subtype: GUID, width: i32, height: i32) -> Option<Self> {
        let packing = match subtype {
            MEDIASUBTYPE_NV12 => Packing::Nv12,
            MEDIASUBTYPE_I420 | MEDIASUBTYPE_IYUV => Packing::I420,
            MEDIASUBTYPE_YV12 => Packing::Yv12,
            MEDIASUBTYPE_YUY2 => Packing::Yuy2,
            MEDIASUBTYPE_RGB24 => Packing::Rgb { size: 3, is_upward: height > 0 },
            MEDIASUBTYPE_RGB32 | MEDIASUBTYPE_ARGB32 => Packing::Rgb { size: 4, is_upward: height > 0 },
            _ => return None,
        };
        let edge = |n: usize| ((2..=4096).contains(&n) && n.is_multiple_of(2)).then_some(n);
        Some(Self { width: edge(usize::try_from(width).ok()?)?, height: edge(height.unsigned_abs() as usize)?, packing })
    }

    fn read(kind: &AM_MEDIA_TYPE) -> Option<Self> {
        if kind.majortype != MEDIATYPE_Video || kind.pbFormat.is_null() {
            return None;
        }
        let size = kind.cbFormat as usize;
        let header = if kind.formattype == FORMAT_VideoInfo && size >= size_of::<VIDEOINFOHEADER>() {
            unsafe { kind.pbFormat.cast::<VIDEOINFOHEADER>().read_unaligned() }.bmiHeader
        } else if kind.formattype == FORMAT_VideoInfo2 && size >= size_of::<VIDEOINFOHEADER2>() {
            unsafe { kind.pbFormat.cast::<VIDEOINFOHEADER2>().read_unaligned() }.bmiHeader
        } else {
            return None;
        };
        Self::new(kind.subtype, header.biWidth, header.biHeight)
    }

    fn is_rgb(self) -> bool {
        matches!(self.packing, Packing::Rgb { .. })
    }

    fn is_bt601(self) -> bool {
        !self.is_rgb() && self.height <= 576
    }

    fn nv12(self, bytes: &[u8]) -> Option<Vec<u8>> {
        let Self { width, height, packing } = self;
        let luma = width * height;
        if let Packing::Rgb { size, is_upward } = packing {
            let pitch = (width * size).next_multiple_of(4);
            let bytes = bytes.get(..pitch * height)?;
            let mut pixels = vec![0; 4 * luma];
            for (line, target) in pixels.chunks_exact_mut(4 * width).enumerate() {
                let line = if is_upward { height - 1 - line } else { line };
                for (target, source) in target.as_chunks_mut().0.iter_mut().zip(bytes[line * pitch..].chunks_exact(size)) {
                    *target = [source[2], source[1], source[0], 255];
                }
            }
            return Some(crate::nv12(&crate::Picture { width: width as u32, height: height as u32, pixels }));
        }
        let mut picture = vec![0; luma / 2 * 3];
        let (y, colors) = picture.split_at_mut(luma);
        if packing == Packing::Yuy2 {
            let rows = bytes.get(..2 * luma)?.chunks_exact(4 * width);
            for ((rows, y), colors) in rows.zip(y.chunks_exact_mut(2 * width)).zip(colors.chunks_exact_mut(width)) {
                for (value, pair) in y.iter_mut().zip(rows.as_chunks::<2>().0) {
                    *value = pair[0];
                }
                let (above, below) = rows.split_at(2 * width);
                for ((value, above), below) in colors.iter_mut().zip(above.as_chunks::<2>().0).zip(below.as_chunks::<2>().0) {
                    *value = u8::midpoint(above[1], below[1]);
                }
            }
            return Some(picture);
        }
        let (source, rest) = bytes.get(..luma / 2 * 3)?.split_at(luma);
        y.copy_from_slice(source);
        if packing == Packing::Nv12 {
            colors.copy_from_slice(rest);
            return Some(picture);
        }
        let (first, second) = rest.split_at(luma / 4);
        let (u, v) = if packing == Packing::I420 { (first, second) } else { (second, first) };
        for ((pair, u), v) in colors.as_chunks_mut().0.iter_mut().zip(u).zip(v) {
            *pair = [*u, *v];
        }
        Some(picture)
    }
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub nv12: Vec<u8>,
    pub bt601: bool,
    pub time: i64,
}

fn now() -> i64 {
    let (mut count, mut rate) = (0, 0);
    let known = unsafe { QueryPerformanceCounter(&mut count).and_then(|()| QueryPerformanceFrequency(&mut rate)) };
    if known.is_err() || rate <= 0 {
        return -1;
    }
    i64::try_from(i128::from(count) * 10_000_000 / i128::from(rate)).unwrap_or(-1)
}

#[derive(Default)]
struct Post {
    picture: Option<Picture>,
    failure: Option<HRESULT>,
}

#[derive(Default)]
struct Inbox {
    post: Mutex<Post>,
    arrived: Condvar,
}

impl Inbox {
    fn change(&self, action: impl FnOnce(&mut Post)) {
        action(&mut lock(&self.post));
        self.arrived.notify_all();
    }
}

fn text(value: &str) -> Result<PWSTR> {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe {
        let target = CoTaskMemAlloc(wide.len() * 2).cast::<u16>();
        if target.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        copy_nonoverlapping(wide.as_ptr(), target, wide.len());
        Ok(PWSTR(target))
    }
}

fn forget(kind: *mut AM_MEDIA_TYPE) {
    unsafe {
        if let Some(kind) = kind.as_mut() {
            CoTaskMemFree(Some(kind.pbFormat.cast()));
            ManuallyDrop::drop(&mut kind.pUnk);
        }
        CoTaskMemFree(Some(kind.cast()));
    }
}

#[implement(IPin, IMemInputPin)]
struct Entry {
    owner: OnceLock<Weak<IBaseFilter>>,
    inbox: Arc<Inbox>,
    source: Mutex<Option<IPin>>,
    shape: Mutex<Option<Shape>>,
}

impl IPin_Impl for Entry_Impl {
    fn Connect(&self, _: Ref<IPin>, _: *const AM_MEDIA_TYPE) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }

    fn ReceiveConnection(&self, source: Ref<IPin>, kind: *const AM_MEDIA_TYPE) -> Result<()> {
        let mut current = lock(&self.source);
        if current.is_some() {
            return Err(VFW_E_ALREADY_CONNECTED.into());
        }
        let shape = unsafe { kind.as_ref() }.and_then(Shape::read).ok_or(VFW_E_TYPE_NOT_ACCEPTED)?;
        *current = Some(source.ok()?.clone());
        *lock(&self.shape) = Some(shape);
        Ok(())
    }

    fn Disconnect(&self) -> Result<()> {
        let source = lock(&self.source).take();
        drop(source);
        Ok(())
    }

    fn ConnectedTo(&self) -> Result<IPin> {
        lock(&self.source).clone().ok_or_else(|| VFW_E_NOT_CONNECTED.into())
    }

    fn ConnectionMediaType(&self, _: *mut AM_MEDIA_TYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryPinInfo(&self, info: *mut PIN_INFO) -> Result<()> {
        let mut known = PIN_INFO { dir: PINDIR_INPUT, ..Default::default() };
        known.pFilter = ManuallyDrop::new(self.owner.get().and_then(Weak::upgrade));
        known.achName[..2].copy_from_slice(&[u16::from(b'I'), u16::from(b'n')]);
        if info.is_null() {
            unsafe { ManuallyDrop::drop(&mut known.pFilter) };
            return Err(E_POINTER.into());
        }
        unsafe { info.write(known) };
        Ok(())
    }

    fn QueryDirection(&self) -> Result<PIN_DIRECTION> {
        Ok(PINDIR_INPUT)
    }

    fn QueryId(&self) -> Result<PWSTR> {
        text("In")
    }

    fn QueryAccept(&self, kind: *const AM_MEDIA_TYPE) -> HRESULT {
        if unsafe { kind.as_ref() }.and_then(Shape::read).is_some() { S_OK } else { S_FALSE }
    }

    fn EnumMediaTypes(&self) -> Result<IEnumMediaTypes> {
        Err(E_NOTIMPL.into())
    }

    fn QueryInternalConnections(&self, _: OutRef<IPin>, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EndOfStream(&self) -> Result<()> {
        self.inbox.change(|post| post.failure = Some(E_FAIL));
        Ok(())
    }

    fn BeginFlush(&self) -> Result<()> {
        Ok(())
    }

    fn EndFlush(&self) -> Result<()> {
        Ok(())
    }

    fn NewSegment(&self, _: i64, _: i64, _: f64) -> Result<()> {
        Ok(())
    }
}

impl IMemInputPin_Impl for Entry_Impl {
    fn GetAllocator(&self) -> Result<IMemAllocator> {
        Err(VFW_E_NO_ALLOCATOR.into())
    }

    fn NotifyAllocator(&self, _: Ref<IMemAllocator>, _: BOOL) -> Result<()> {
        Ok(())
    }

    fn GetAllocatorRequirements(&self) -> Result<ALLOCATOR_PROPERTIES> {
        Err(E_NOTIMPL.into())
    }

    fn Receive(&self, sample: Ref<IMediaSample>) -> Result<()> {
        self.take(sample.ok()?);
        Ok(())
    }

    fn ReceiveMultiple(&self, samples: *const Option<IMediaSample>, count: i32) -> Result<i32> {
        let size = usize::try_from(count).ok().filter(|_| !samples.is_null()).ok_or(E_POINTER)?;
        unsafe { slice::from_raw_parts(samples, size) }.iter().flatten().for_each(|sample| self.take(sample));
        Ok(count)
    }

    fn ReceiveCanBlock(&self) -> Result<()> {
        Ok(())
    }
}

impl Entry {
    fn take(&self, sample: &IMediaSample) {
        let time = now();
        let mut shape = lock(&self.shape);
        if let Ok(kind) = unsafe { sample.GetMediaType() }
            && !kind.is_null()
        {
            *shape = unsafe { kind.as_ref() }.and_then(Shape::read);
            forget(kind);
        }
        let picture = shape.and_then(|shape| {
            let bytes = unsafe {
                let start = sample.GetPointer().ok()?;
                let size = usize::try_from(sample.GetActualDataLength()).ok()?;
                if start.is_null() {
                    return None;
                }
                slice::from_raw_parts(start, size)
            };
            Some(Picture { width: shape.width as u32, height: shape.height as u32, nv12: shape.nv12(bytes)?, bt601: shape.is_bt601(), time })
        });
        self.inbox.change(|post| match picture {
            Some(picture) => post.picture = Some(picture),
            None => post.failure = Some(VFW_E_TYPE_NOT_ACCEPTED),
        });
    }
}

#[implement(IEnumPins)]
struct Pins {
    pin: IPin,
    is_read: AtomicBool,
}

impl IEnumPins_Impl for Pins_Impl {
    fn Next(&self, count: u32, pins: *mut Option<IPin>, read: *mut u32) -> HRESULT {
        if pins.is_null() {
            return E_POINTER;
        }
        let given = u32::from(count > 0 && !self.is_read.swap(count > 0, Ordering::Relaxed));
        unsafe {
            if given > 0 {
                pins.write(Some(self.pin.clone()));
            }
            if !read.is_null() {
                read.write(given);
            }
        }
        if given == count { S_OK } else { S_FALSE }
    }

    fn Skip(&self, count: u32) -> Result<()> {
        self.is_read.fetch_or(count > 0, Ordering::Relaxed);
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        self.is_read.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumPins> {
        Ok(Pins { pin: self.pin.clone(), is_read: AtomicBool::new(self.is_read.load(Ordering::Relaxed)) }.into())
    }
}

#[implement(IBaseFilter)]
struct Sink {
    pin: IPin,
    graph: AtomicPtr<c_void>,
    state: AtomicI32,
    clock: Mutex<Option<IReferenceClock>>,
}

impl IPersist_Impl for Sink_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        Err(E_NOTIMPL.into())
    }
}

impl IMediaFilter_Impl for Sink_Impl {
    fn Stop(&self) -> Result<()> {
        self.state.store(State_Stopped.0, Ordering::Relaxed);
        Ok(())
    }

    fn Pause(&self) -> Result<()> {
        self.state.store(State_Paused.0, Ordering::Relaxed);
        Ok(())
    }

    fn Run(&self, _: i64) -> Result<()> {
        self.state.store(State_Running.0, Ordering::Relaxed);
        Ok(())
    }

    fn GetState(&self, _: u32) -> Result<FILTER_STATE> {
        Ok(FILTER_STATE(self.state.load(Ordering::Relaxed)))
    }

    fn SetSyncSource(&self, clock: Ref<IReferenceClock>) -> Result<()> {
        let old = replace(&mut *lock(&self.clock), clock.cloned());
        drop(old);
        Ok(())
    }

    fn GetSyncSource(&self) -> Result<IReferenceClock> {
        lock(&self.clock).clone().ok_or_else(|| E_FAIL.into())
    }
}

impl IBaseFilter_Impl for Sink_Impl {
    fn EnumPins(&self) -> Result<IEnumPins> {
        Ok(Pins { pin: self.pin.clone(), is_read: AtomicBool::new(false) }.into())
    }

    fn FindPin(&self, id: &PCWSTR) -> Result<IPin> {
        if !id.is_null() && unsafe { id.to_string() }.is_ok_and(|id| id == "In") { Ok(self.pin.clone()) } else { Err(VFW_E_NOT_FOUND.into()) }
    }

    fn QueryFilterInfo(&self, info: *mut FILTER_INFO) -> Result<()> {
        if info.is_null() {
            return Err(E_POINTER.into());
        }
        let graph = self.graph.load(Ordering::Relaxed);
        let known = FILTER_INFO { pGraph: ManuallyDrop::new(unsafe { IFilterGraph::from_raw_borrowed(&graph) }.cloned()), ..Default::default() };
        unsafe { info.write(known) };
        Ok(())
    }

    fn JoinFilterGraph(&self, graph: Ref<IFilterGraph>, _: &PCWSTR) -> Result<()> {
        self.graph.store(graph.as_ref().map_or(null_mut(), Interface::as_raw), Ordering::Relaxed);
        Ok(())
    }

    fn QueryVendorInfo(&self) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
}

fn is_named(camera: &IMoniker, link: &str) -> Result<bool> {
    unsafe {
        let name = camera.GetDisplayName(None, None)?;
        let full = name.to_string();
        CoTaskMemFree(Some(name.0.cast()));
        if full.is_ok_and(|full| full.rsplit('\\').next().is_some_and(|id| id.eq_ignore_ascii_case(link))) {
            return Ok(true);
        }
        let mut path = VARIANT::default();
        camera.BindToStorage::<_, _, IPropertyBag>(None, None)?.Read(w!("DevicePath"), &mut path, None)?;
        Ok(BSTR::try_from(&path)?.to_string().eq_ignore_ascii_case(link))
    }
}

fn find(link: &str) -> Result<IBaseFilter> {
    unsafe {
        let devices: ICreateDevEnum = CoCreateInstance(&CLSID_SystemDeviceEnum, None, CLSCTX_INPROC_SERVER)?;
        let mut cameras = None;
        devices.CreateClassEnumerator(&CLSID_VideoInputDeviceCategory, &mut cameras, 0)?;
        let cameras = cameras.ok_or(VFW_E_NOT_FOUND)?;
        let mut camera = [None];
        while cameras.Next(&mut camera, None) == S_OK {
            if let Some(camera) = camera[0].take()
                && is_named(&camera, link).unwrap_or(false)
            {
                return camera.BindToObject(None, None);
            }
        }
        Err(VFW_E_NOT_FOUND.into())
    }
}

fn output(camera: &IBaseFilter) -> Result<IPin> {
    unsafe {
        let pins = camera.EnumPins()?;
        let mut pin = [None];
        while pins.Next(&mut pin, None) == S_OK {
            if let Some(pin) = pin[0].take()
                && pin.QueryDirection()? == PINDIR_OUTPUT
            {
                return Ok(pin);
            }
        }
        Err(VFW_E_NOT_FOUND.into())
    }
}

fn connect(graph: &IGraphBuilder, from: &IPin, to: &IPin) -> Result<()> {
    unsafe {
        for is_rgb in [false, true] {
            let Ok(kinds) = from.EnumMediaTypes() else { break };
            let mut kind = [null_mut()];
            while kinds.Next(&mut kind, None) == S_OK {
                let fits = kind[0].as_ref().and_then(Shape::read).is_some_and(|shape| shape.is_rgb() == is_rgb);
                let joined = fits && graph.ConnectDirect(from, to, Some(kind[0])).is_ok();
                forget(kind[0]);
                if joined {
                    return Ok(());
                }
            }
        }
        graph.Connect(from, to)
    }
}

pub struct Webcam {
    graph: IGraphBuilder,
    control: IMediaControl,
    filters: [IBaseFilter; 2],
    inbox: Arc<Inbox>,
}

impl Webcam {
    pub fn open(link: &str) -> Result<Self> {
        Self::start(find(link)?)
    }

    fn start(camera: IBaseFilter) -> Result<Self> {
        let inbox = Arc::<Inbox>::default();
        let entry = ComObject::new(Entry { owner: OnceLock::new(), inbox: inbox.clone(), source: Mutex::default(), shape: Mutex::default() });
        let pin: IPin = entry.to_interface();
        let sink: IBaseFilter = Sink { pin: pin.clone(), graph: AtomicPtr::default(), state: AtomicI32::default(), clock: Mutex::default() }.into();
        let _ = entry.owner.set(sink.downgrade()?);
        let graph: IGraphBuilder = unsafe { CoCreateInstance(&CLSID_FilterGraph, None, CLSCTX_INPROC_SERVER)? };
        let webcam = Self { control: graph.cast()?, graph, filters: [camera, sink], inbox };
        unsafe {
            webcam.graph.AddFilter(&webcam.filters[0], w!("Camera"))?;
            webcam.graph.AddFilter(&webcam.filters[1], w!("Loom"))?;
            connect(&webcam.graph, &output(&webcam.filters[0])?, &pin)?;
            webcam.control.Run()?;
        }
        Ok(webcam)
    }

    pub fn next(&self, wait: Duration) -> Result<Option<Picture>> {
        let (mut post, _) = self
            .inbox
            .arrived
            .wait_timeout_while(lock(&self.inbox.post), wait, |post| post.picture.is_none() && post.failure.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        match post.failure {
            Some(code) => Err(code.into()),
            None => Ok(post.picture.take()),
        }
    }
}

impl Drop for Webcam {
    fn drop(&mut self) {
        unsafe {
            let _ = self.control.Stop();
            for filter in &self.filters {
                let _ = self.graph.RemoveFilter(filter);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use windows::core::IUnknownImpl;
    use windows::Win32::{
        Graphics::Gdi::BITMAPINFOHEADER,
        Media::{
            DirectShow::IEnumMediaTypes_Impl,
            MediaFoundation::{CLSID_MemoryAllocator, MEDIASUBTYPE_UYVY, MEDIATYPE_Audio},
        },
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
    };

    type Kind = (GUID, i32, i32);

    fn media(&(subtype, width, height): &Kind) -> *mut AM_MEDIA_TYPE {
        let header = VIDEOINFOHEADER { bmiHeader: BITMAPINFOHEADER { biWidth: width, biHeight: height, ..Default::default() }, ..Default::default() };
        let size = size_of::<VIDEOINFOHEADER>();
        unsafe {
            let format = CoTaskMemAlloc(size).cast::<VIDEOINFOHEADER>();
            format.write_unaligned(header);
            let kind = CoTaskMemAlloc(size_of::<AM_MEDIA_TYPE>()).cast::<AM_MEDIA_TYPE>();
            kind.write(AM_MEDIA_TYPE {
                majortype: MEDIATYPE_Video,
                subtype,
                formattype: FORMAT_VideoInfo,
                cbFormat: size as u32,
                pbFormat: format.cast(),
                ..Default::default()
            });
            kind
        }
    }

    #[implement(IEnumMediaTypes)]
    struct Kinds(Vec<Kind>, AtomicUsize);

    impl IEnumMediaTypes_Impl for Kinds_Impl {
        fn Next(&self, _: u32, kinds: *mut *mut AM_MEDIA_TYPE, _: *mut u32) -> HRESULT {
            let Some(kind) = self.0.get(self.1.fetch_add(1, Ordering::Relaxed)) else { return S_FALSE };
            unsafe { kinds.write(media(kind)) };
            S_OK
        }

        fn Skip(&self, _: u32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }

        fn Reset(&self) -> Result<()> {
            self.1.store(0, Ordering::Relaxed);
            Ok(())
        }

        fn Clone(&self) -> Result<IEnumMediaTypes> {
            Err(E_NOTIMPL.into())
        }
    }

    #[implement(IPin)]
    struct Exit {
        owner: OnceLock<Weak<IBaseFilter>>,
        kinds: Vec<Kind>,
        target: Mutex<Option<IPin>>,
        samples: Mutex<Option<IMemAllocator>>,
    }

    impl IPin_Impl for Exit_Impl {
        fn Connect(&self, target: Ref<IPin>, kind: *const AM_MEDIA_TYPE) -> Result<()> {
            let target = target.ok()?;
            unsafe {
                target.ReceiveConnection(&self.to_object().to_interface::<IPin>(), kind)?;
                let input: IMemInputPin = target.cast()?;
                assert_eq!(input.GetAllocator().unwrap_err().code(), VFW_E_NO_ALLOCATOR);
                let samples: IMemAllocator = CoCreateInstance(&CLSID_MemoryAllocator, None, CLSCTX_INPROC_SERVER)?;
                samples.SetProperties(&ALLOCATOR_PROPERTIES { cBuffers: 2, cbBuffer: 256, cbAlign: 1, cbPrefix: 0 })?;
                samples.Commit()?;
                input.NotifyAllocator(&samples, false)?;
                *lock(&self.samples) = Some(samples);
            }
            *lock(&self.target) = Some(target.clone());
            Ok(())
        }

        fn ReceiveConnection(&self, _: Ref<IPin>, _: *const AM_MEDIA_TYPE) -> Result<()> {
            Err(E_UNEXPECTED.into())
        }

        fn Disconnect(&self) -> Result<()> {
            let target = lock(&self.target).take();
            drop(target);
            Ok(())
        }

        fn ConnectedTo(&self) -> Result<IPin> {
            lock(&self.target).clone().ok_or_else(|| VFW_E_NOT_CONNECTED.into())
        }

        fn ConnectionMediaType(&self, _: *mut AM_MEDIA_TYPE) -> Result<()> {
            Err(E_NOTIMPL.into())
        }

        fn QueryPinInfo(&self, info: *mut PIN_INFO) -> Result<()> {
            let owner = self.owner.get().and_then(Weak::upgrade);
            unsafe { info.write(PIN_INFO { pFilter: ManuallyDrop::new(owner), dir: PINDIR_OUTPUT, ..Default::default() }) };
            Ok(())
        }

        fn QueryDirection(&self) -> Result<PIN_DIRECTION> {
            Ok(PINDIR_OUTPUT)
        }

        fn QueryId(&self) -> Result<PWSTR> {
            text("Out")
        }

        fn QueryAccept(&self, _: *const AM_MEDIA_TYPE) -> HRESULT {
            S_OK
        }

        fn EnumMediaTypes(&self) -> Result<IEnumMediaTypes> {
            Ok(Kinds(self.kinds.clone(), AtomicUsize::new(0)).into())
        }

        fn QueryInternalConnections(&self, _: OutRef<IPin>, _: *mut u32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }

        fn EndOfStream(&self) -> Result<()> {
            Err(E_UNEXPECTED.into())
        }

        fn BeginFlush(&self) -> Result<()> {
            Err(E_UNEXPECTED.into())
        }

        fn EndFlush(&self) -> Result<()> {
            Err(E_UNEXPECTED.into())
        }

        fn NewSegment(&self, _: i64, _: i64, _: f64) -> Result<()> {
            Ok(())
        }
    }

    fn camera(kinds: &[Kind]) -> (ComObject<Exit>, Result<Webcam>) {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let exit = ComObject::new(Exit { owner: OnceLock::new(), kinds: kinds.to_vec(), target: Mutex::default(), samples: Mutex::default() });
        let filter: IBaseFilter = Sink { pin: exit.to_interface(), graph: AtomicPtr::default(), state: AtomicI32::default(), clock: Mutex::default() }.into();
        assert!(exit.owner.set(filter.downgrade().unwrap()).is_ok());
        (exit, Webcam::start(filter))
    }

    fn send(exit: &Exit, bytes: &[u8], kind: Option<Kind>) {
        let input: IMemInputPin = lock(&exit.target).as_ref().unwrap().cast().unwrap();
        let samples = lock(&exit.samples).clone().unwrap();
        unsafe {
            let mut sample = None;
            samples.GetBuffer(&mut sample, None, None, 0).unwrap();
            let sample = sample.unwrap();
            copy_nonoverlapping(bytes.as_ptr(), sample.GetPointer().unwrap(), bytes.len());
            sample.SetActualDataLength(bytes.len() as i32).unwrap();
            if let Some(kind) = kind {
                let kind = media(&kind);
                sample.SetMediaType(kind).unwrap();
                forget(kind);
            }
            input.Receive(&sample).unwrap();
        }
    }

    fn next(webcam: &Webcam) -> Result<Option<(u32, u32, Vec<u8>)>> {
        Ok(webcam.next(Duration::ZERO)?.map(|picture| (picture.width, picture.height, picture.nv12)))
    }

    const ROWS: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

    #[test]
    fn a_camera_is_connected_and_its_newest_picture_is_read_once() {
        let (exit, webcam) = camera(&[(MEDIASUBTYPE_RGB24, 4, 2), (MEDIASUBTYPE_NV12, 3, 2), (MEDIASUBTYPE_NV12, 4, -2), (MEDIASUBTYPE_YUY2, 4, 2)]);
        let webcam = webcam.unwrap();
        assert_eq!(next(&webcam).unwrap(), None);
        send(&exit, &[0; 12], None);
        let before = now();
        send(&exit, &ROWS, None);
        let picture = webcam.next(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!((picture.width, picture.height, picture.nv12), (4, 2, ROWS.to_vec()));
        assert!((before..=now()).contains(&picture.time));
        assert_eq!(next(&webcam).unwrap(), None);
        drop(webcam);
        assert!(lock(&exit.target).is_none());
    }

    #[test]
    fn a_new_size_is_followed_and_an_unknown_picture_ends_the_camera() {
        let (exit, webcam) = camera(&[(MEDIASUBTYPE_NV12, 4, 2)]);
        let webcam = webcam.unwrap();
        send(&exit, &ROWS[..6], Some((MEDIASUBTYPE_NV12, 2, 2)));
        assert_eq!(next(&webcam).unwrap(), Some((2, 2, ROWS[..6].to_vec())));
        send(&exit, &ROWS[6..], None);
        assert_eq!(next(&webcam).unwrap(), Some((2, 2, ROWS[6..].to_vec())));
        send(&exit, &ROWS, Some((MEDIASUBTYPE_UYVY, 2, 2)));
        assert_eq!(next(&webcam).unwrap_err().code(), VFW_E_TYPE_NOT_ACCEPTED);
        let (exit, webcam) = camera(&[(MEDIASUBTYPE_NV12, 4, 2)]);
        send(&exit, &ROWS[..11], None);
        assert!(next(&webcam.unwrap()).is_err());
        let (exit, webcam) = camera(&[(MEDIASUBTYPE_NV12, 4, 2)]);
        unsafe { lock(&exit.target).as_ref().unwrap().EndOfStream().unwrap() };
        assert_eq!(next(&webcam.unwrap()).unwrap_err().code(), E_FAIL);
    }

    #[test]
    fn a_camera_without_a_usable_format_or_name_is_refused() {
        assert!(camera(&[(MEDIASUBTYPE_NV12, 4098, 2)]).1.is_err());
        assert!(camera(&[]).1.is_err());
        for link in ["", "{", "{00000000-0000-0000-0000-000000000001}"] {
            assert!(Webcam::open(link).is_err());
        }
    }

    #[test]
    fn a_camera_that_gives_only_rgb_is_shown_upright_and_in_its_colours() {
        let [red, blue] = [[0, 0, 255, 0], [255, 0, 0, 0]];
        for (subtype, size) in [(MEDIASUBTYPE_RGB24, 3), (MEDIASUBTYPE_RGB32, 4), (MEDIASUBTYPE_ARGB32, 4)] {
            for (height, rows) in [(4, [blue, blue, red, red]), (-4, [red, red, blue, blue])] {
                let (exit, webcam) = camera(&[(subtype, 2, height)]);
                let webcam = webcam.unwrap();
                let bytes = rows.map(|color| [&color[..size], &color[..size], &[9; 2][..8 - 2 * size]].concat()).concat();
                send(&exit, &bytes, None);
                assert_eq!(Shape::new(subtype, 2, height).unwrap().nv12(&bytes[1..]), None);
                assert_eq!(next(&webcam).unwrap(), Some((2, 4, vec![63, 63, 63, 63, 32, 32, 32, 32, 102, 240, 240, 118])));
            }
        }
    }

    #[test]
    fn a_small_picture_is_bt601_unless_the_camera_gives_rgb() {
        for (subtype, bytes, bt601) in [(MEDIASUBTYPE_NV12, &ROWS[..], true), (MEDIASUBTYPE_RGB32, &[0; 32], false)] {
            let (exit, webcam) = camera(&[(subtype, 4, 2)]);
            let webcam = webcam.unwrap();
            send(&exit, bytes, None);
            assert_eq!(webcam.next(Duration::ZERO).unwrap().unwrap().bt601, bt601);
        }
        assert_eq!([576, 578].map(|height| Shape::new(MEDIASUBTYPE_NV12, 4, height).unwrap().is_bt601()), [true, false]);
    }

    #[test]
    fn every_packing_gives_the_same_picture() {
        let planar = [1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 10, 12];
        let packed = [1, 8, 2, 10, 3, 9, 4, 11, 5, 10, 6, 11, 7, 13, 8, 13];
        let swapped = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 9, 11];
        for (subtype, bytes) in [
            (MEDIASUBTYPE_NV12, &ROWS[..]),
            (MEDIASUBTYPE_I420, &planar),
            (MEDIASUBTYPE_IYUV, &planar),
            (MEDIASUBTYPE_YV12, &swapped),
            (MEDIASUBTYPE_YUY2, &packed),
        ] {
            let shape = Shape::new(subtype, 4, 2).unwrap();
            assert_eq!(shape.nv12(bytes), Some(ROWS.to_vec()), "{shape:?}");
            assert_eq!(shape.nv12(&bytes[1..]), None);
        }
        for (width, height) in [(0, 2), (3, 2), (4, 1), (-4, 2), (4098, 2), (2, i32::MIN)] {
            assert_eq!(Shape::new(MEDIASUBTYPE_NV12, width, height), None);
        }
    }

    #[test]
    fn a_short_or_foreign_format_is_not_read() {
        let kind = media(&(MEDIASUBTYPE_NV12, 4, 2));
        let known = unsafe { kind.as_mut().unwrap() };
        assert!(Shape::read(known).is_some());
        known.cbFormat -= 1;
        assert_eq!(Shape::read(known), None);
        known.cbFormat += 1;
        known.formattype = FORMAT_VideoInfo2;
        assert_eq!(Shape::read(known), None);
        known.formattype = FORMAT_VideoInfo;
        known.majortype = MEDIATYPE_Audio;
        assert_eq!(Shape::read(known), None);
        forget(kind);
    }
}
