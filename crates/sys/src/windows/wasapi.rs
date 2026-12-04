// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! WASAPI, the Windows Audio Session API: the COM interfaces that find the
//! default output device and play to it in shared mode, and the wave format
//! they take.
//!
//! Each interface is a pointer to its table of methods (its vtable), which
//! lists every method in the header's order, from `IUnknown`'s three up to
//! the last one called here. A method nothing calls is a `usize`, named in
//! its doc. COM's objects are made with `CoCreateInstance` (in `ole32`) and
//! freed with their `Release`; each one is called on the thread that made
//! it, which started COM in the multithreaded model.
//!
//! Sources: `unknwn.h`, `mmdeviceapi.h`, `audioclient.h`,
//! `audiosessiontypes.h`, `mmreg.h` and `ksmedia.h` of the Windows SDK
//! 10.0.26100.0, checked against it by a C program on 2026-12-04.

// The types, methods and parameters keep the names their headers give them,
// so that each one can be compared with its header.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};

use super::types::{GUID, HANDLE, HRESULT};

/// A time in units of 100 ns. `ReferenceTime.h`: `typedef LONGLONG
/// REFERENCE_TIME;`
pub type REFERENCE_TIME = i64;

/// The class of the object that lists the audio devices. `mmdeviceapi.h`:
/// `class DECLSPEC_UUID("BCDE0395-E52F-467C-8E3D-C4579291692E")
/// MMDeviceEnumerator;`
pub const CLSID_MMDeviceEnumerator: GUID = GUID {
    Data1: 0xBCDE_0395,
    Data2: 0xE52F,
    Data3: 0x467C,
    Data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};

/// [`IMMDeviceEnumerator`]'s interface id. `mmdeviceapi.h`:
/// `MIDL_INTERFACE("A95664D2-9614-4F35-A746-DE8DB63617E6")`
pub const IID_IMMDeviceEnumerator: GUID = GUID {
    Data1: 0xA956_64D2,
    Data2: 0x9614,
    Data3: 0x4F35,
    Data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};

/// [`IAudioClient`]'s interface id. `audioclient.h`:
/// `MIDL_INTERFACE("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2")`
pub const IID_IAudioClient: GUID = GUID {
    Data1: 0x1CB9_AD4C,
    Data2: 0xDBFA,
    Data3: 0x4C32,
    Data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
};

/// [`IAudioRenderClient`]'s interface id. `audioclient.h`:
/// `MIDL_INTERFACE("F294ACFC-3146-4483-A7BF-ADDCA7C260E2")`
pub const IID_IAudioRenderClient: GUID = GUID {
    Data1: 0xF294_ACFC,
    Data2: 0x3146,
    Data3: 0x4483,
    Data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
};

/// The sub-format of 32-bit floating-point samples, from −1 to 1, in a
/// [`WAVEFORMATEXTENSIBLE`]. `ksmedia.h`:
/// `STATIC_KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` is
/// `DEFINE_WAVEFORMATEX_GUID(WAVE_FORMAT_IEEE_FLOAT)`, that is
/// `00000003-0000-0010-8000-00aa00389b71`.
pub const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID {
    Data1: 0x0000_0003,
    Data2: 0x0000,
    Data3: 0x0010,
    Data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

/// [`IMMDeviceEnumeratorVtbl::GetDefaultAudioEndpoint`]'s direction: a device
/// that plays. `mmdeviceapi.h`: `eRender = 0` (the first of `EDataFlow`)
pub const eRender: i32 = 0;

/// [`IMMDeviceEnumeratorVtbl::GetDefaultAudioEndpoint`]'s role: the device for
/// games, system sounds and voice commands. `mmdeviceapi.h`:
/// `eConsole = 0` (in `ERole`)
pub const eConsole: i32 = 0;

/// [`IAudioClientVtbl::Initialize`]'s mode: the stream shares the device
/// with others, through the system's audio engine, which mixes them.
/// `audiosessiontypes.h`: `AUDCLNT_SHAREMODE_SHARED,` (the first of
/// `enum _AUDCLNT_SHAREMODE`)
pub const AUDCLNT_SHAREMODE_SHARED: i32 = 0;

/// For [`IAudioClientVtbl::Initialize`]: the system signals an event, set
/// with `SetEventHandle`, each time the buffer has room.
/// `audiosessiontypes.h`: `#define AUDCLNT_STREAMFLAGS_EVENTCALLBACK
/// 0x00040000`
pub const AUDCLNT_STREAMFLAGS_EVENTCALLBACK: u32 = 0x0004_0000;

/// For [`IAudioClientVtbl::Initialize`], with
/// [`AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`]: the rate converter is of the
/// default quality, rather than the cheapest. `audiosessiontypes.h`:
/// `#define AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY 0x08000000`
pub const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;

/// For [`IAudioClientVtbl::Initialize`] in shared mode: the system converts
/// the stream's rate and channels to the device's, where they differ.
/// `audiosessiontypes.h`: `#define AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
/// 0x80000000`
pub const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;

/// The device was unplugged, disabled or taken by another program: the
/// stream that played to it is dead. `audioclient.h`:
/// `#define AUDCLNT_E_DEVICE_INVALIDATED AUDCLNT_ERR(0x004)`, where
/// `AUDCLNT_ERR(n)` is `MAKE_HRESULT(SEVERITY_ERROR, FACILITY_AUDCLNT, n)`
/// and `FACILITY_AUDCLNT` is `0x889`.
pub const AUDCLNT_E_DEVICE_INVALIDATED: HRESULT = 0x8889_0004_u32.cast_signed();

/// The device does not take the format, even converted. `audioclient.h`:
/// `#define AUDCLNT_E_UNSUPPORTED_FORMAT AUDCLNT_ERR(0x008)`
pub const AUDCLNT_E_UNSUPPORTED_FORMAT: HRESULT = 0x8889_0008_u32.cast_signed();

/// Another program holds the device in exclusive mode. `audioclient.h`:
/// `#define AUDCLNT_E_DEVICE_IN_USE AUDCLNT_ERR(0x00a)`
pub const AUDCLNT_E_DEVICE_IN_USE: HRESULT = 0x8889_000A_u32.cast_signed();

/// The system could not make the device's endpoint, as when the device was
/// unplugged, disabled or reconfigured while the stream was set up.
/// `audioclient.h`: `#define AUDCLNT_E_ENDPOINT_CREATE_FAILED
/// AUDCLNT_ERR(0x00f)`
pub const AUDCLNT_E_ENDPOINT_CREATE_FAILED: HRESULT = 0x8889_000F_u32.cast_signed();

/// The Windows Audio service is not running. `audioclient.h`:
/// `#define AUDCLNT_E_SERVICE_NOT_RUNNING AUDCLNT_ERR(0x010)`
pub const AUDCLNT_E_SERVICE_NOT_RUNNING: HRESULT = 0x8889_0010_u32.cast_signed();

/// [`IMMDeviceEnumeratorVtbl::GetDefaultAudioEndpoint`]'s error when there is
/// no device of that direction and role. It is
/// `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`; `winerror.h`: `#define
/// ERROR_NOT_FOUND 1168L`.
pub const E_NOTFOUND: HRESULT = 0x8007_0490_u32.cast_signed();

/// A [`WAVEFORMATEX`] that a [`WAVEFORMATEXTENSIBLE`] extends. `mmreg.h`:
/// `#define WAVE_FORMAT_EXTENSIBLE 0xFFFE`
pub const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// A channel mask of the front center speaker alone. `ksmedia.h`:
/// `#define KSAUDIO_SPEAKER_MONO (SPEAKER_FRONT_CENTER)`, where
/// `SPEAKER_FRONT_CENTER` is `0x4`.
pub const KSAUDIO_SPEAKER_MONO: u32 = 0x4;

/// Front left, then front right. `ksmedia.h`: `#define
/// KSAUDIO_SPEAKER_STEREO (SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT)`,
/// which are `0x1` and `0x2`.
pub const KSAUDIO_SPEAKER_STEREO: u32 = 0x3;

/// Front left, front right, front center. `ksmedia.h`: `#define
/// KSAUDIO_SPEAKER_3POINT0 (SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT |
/// SPEAKER_FRONT_CENTER)`
pub const KSAUDIO_SPEAKER_3POINT0: u32 = 0x7;

/// Front left and right, back left and right. `ksmedia.h`: `#define
/// KSAUDIO_SPEAKER_QUAD (SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT |
/// SPEAKER_BACK_LEFT | SPEAKER_BACK_RIGHT)`, the last two `0x10` and
/// `0x20`.
pub const KSAUDIO_SPEAKER_QUAD: u32 = 0x33;

/// Front left, right and center, side left and right. `ksmedia.h`:
/// `#define KSAUDIO_SPEAKER_5POINT0 (SPEAKER_FRONT_LEFT |
/// SPEAKER_FRONT_RIGHT | SPEAKER_FRONT_CENTER | SPEAKER_SIDE_LEFT |
/// SPEAKER_SIDE_RIGHT)`, the last two `0x200` and `0x400`.
pub const KSAUDIO_SPEAKER_5POINT0: u32 = 0x607;

/// As [`KSAUDIO_SPEAKER_5POINT0`], with the low-frequency speaker (`0x8`)
/// after the center. `ksmedia.h`: `#define KSAUDIO_SPEAKER_5POINT1_SURROUND
/// (SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT | SPEAKER_FRONT_CENTER |
/// SPEAKER_LOW_FREQUENCY | SPEAKER_SIDE_LEFT | SPEAKER_SIDE_RIGHT)`
pub const KSAUDIO_SPEAKER_5POINT1_SURROUND: u32 = 0x60F;

/// Front left, right and center, back left and right, side left and
/// right. `ksmedia.h`: `#define KSAUDIO_SPEAKER_7POINT0
/// (SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT | SPEAKER_FRONT_CENTER |
/// SPEAKER_BACK_LEFT | SPEAKER_BACK_RIGHT | SPEAKER_SIDE_LEFT |
/// SPEAKER_SIDE_RIGHT)`
pub const KSAUDIO_SPEAKER_7POINT0: u32 = 0x637;

/// As [`KSAUDIO_SPEAKER_7POINT0`], with the low-frequency speaker.
/// `ksmedia.h`: `#define KSAUDIO_SPEAKER_7POINT1_SURROUND
/// (SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT | SPEAKER_FRONT_CENTER |
/// SPEAKER_LOW_FREQUENCY | SPEAKER_BACK_LEFT | SPEAKER_BACK_RIGHT |
/// SPEAKER_SIDE_LEFT | SPEAKER_SIDE_RIGHT)`
pub const KSAUDIO_SPEAKER_7POINT1_SURROUND: u32 = 0x63F;

/// A wave format's common part. `mmreg.h`, which packs its structures to
/// one byte: `typedef struct tWAVEFORMATEX { WORD wFormatTag; WORD
/// nChannels; DWORD nSamplesPerSec; DWORD nAvgBytesPerSec; WORD
/// nBlockAlign; WORD wBitsPerSample; WORD cbSize; } WAVEFORMATEX;`
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct WAVEFORMATEX {
    /// The format, such as [`WAVE_FORMAT_EXTENSIBLE`].
    pub wFormatTag: u16,
    /// The channels of a frame.
    pub nChannels: u16,
    /// The frames a second.
    pub nSamplesPerSec: u32,
    /// The bytes a second: the rate times `nBlockAlign`.
    pub nAvgBytesPerSec: u32,
    /// The bytes of a frame.
    pub nBlockAlign: u16,
    /// The bits of a sample's container.
    pub wBitsPerSample: u16,
    /// The bytes that follow this structure: 22 for a
    /// [`WAVEFORMATEXTENSIBLE`].
    pub cbSize: u16,
}

const _: () = assert!(size_of::<WAVEFORMATEX>() == 18);
const _: () = assert!(align_of::<WAVEFORMATEX>() == 1);
const _: () = assert!(offset_of!(WAVEFORMATEX, nSamplesPerSec) == 4);
const _: () = assert!(offset_of!(WAVEFORMATEX, nBlockAlign) == 12);
const _: () = assert!(offset_of!(WAVEFORMATEX, cbSize) == 16);

/// A wave format with its channels' speakers and its samples' type.
/// `mmreg.h`: `typedef struct { WAVEFORMATEX Format; union { WORD
/// wValidBitsPerSample; WORD wSamplesPerBlock; WORD wReserved; } Samples;
/// DWORD dwChannelMask; GUID SubFormat; } WAVEFORMATEXTENSIBLE;` The union
/// is its first member, `wValidBitsPerSample`, here.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct WAVEFORMATEXTENSIBLE {
    /// The common part, whose `wFormatTag` is [`WAVE_FORMAT_EXTENSIBLE`].
    pub Format: WAVEFORMATEX,
    /// The bits of a sample that carry it, at most `wBitsPerSample`.
    pub wValidBitsPerSample: u16,
    /// Which speaker each channel is, in order: a `KSAUDIO_SPEAKER_*` mask.
    pub dwChannelMask: u32,
    /// The samples' type, such as [`KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`].
    pub SubFormat: GUID,
}

const _: () = assert!(size_of::<WAVEFORMATEXTENSIBLE>() == 40);
const _: () = assert!(align_of::<WAVEFORMATEXTENSIBLE>() == 1);
const _: () = assert!(offset_of!(WAVEFORMATEXTENSIBLE, wValidBitsPerSample) == 18);
const _: () = assert!(offset_of!(WAVEFORMATEXTENSIBLE, dwChannelMask) == 20);
const _: () = assert!(offset_of!(WAVEFORMATEXTENSIBLE, SubFormat) == 24);

/// The methods every COM interface starts with. `unknwn.h`: `IUnknown`.
#[repr(C)]
pub struct IUnknownVtbl {
    /// `QueryInterface`, which nothing here calls.
    pub QueryInterface: usize,
    /// `AddRef`, which nothing here calls.
    pub AddRef: usize,
    /// Gives up one reference to the object, and frees it with the last.
    /// Returns the references left, which is for tests only.
    /// `ULONG Release(void)`
    pub Release: unsafe extern "system" fn(This: *mut IUnknown) -> u32,
}

/// Any COM object, as its first three methods see it: every interface
/// below can be released as one.
#[repr(C)]
pub struct IUnknown {
    /// The object's methods.
    pub lpVtbl: *const IUnknownVtbl,
}

/// The object that lists the audio devices. `mmdeviceapi.h`.
#[repr(C)]
pub struct IMMDeviceEnumerator {
    /// The object's methods.
    pub lpVtbl: *const IMMDeviceEnumeratorVtbl,
}

/// [`IMMDeviceEnumerator`]'s methods, up to the last one called.
#[repr(C)]
pub struct IMMDeviceEnumeratorVtbl {
    /// `IUnknown`'s.
    pub base: IUnknownVtbl,
    /// `EnumAudioEndpoints`, which nothing here calls.
    pub EnumAudioEndpoints: usize,
    /// Gives the default device of a direction (`dataFlow`, such as
    /// [`eRender`]) and role, in `*ppEndpoint`, which the caller releases.
    /// Returns [`E_NOTFOUND`] where there is none.
    /// `HRESULT GetDefaultAudioEndpoint(EDataFlow dataFlow, ERole role,
    /// IMMDevice **ppEndpoint)`
    pub GetDefaultAudioEndpoint: unsafe extern "system" fn(
        This: *mut IMMDeviceEnumerator,
        dataFlow: i32,
        role: i32,
        ppEndpoint: *mut *mut IMMDevice,
    ) -> HRESULT,
}

/// An audio device. `mmdeviceapi.h`.
#[repr(C)]
pub struct IMMDevice {
    /// The object's methods.
    pub lpVtbl: *const IMMDeviceVtbl,
}

/// [`IMMDevice`]'s methods, up to the last one called.
#[repr(C)]
pub struct IMMDeviceVtbl {
    /// `IUnknown`'s.
    pub base: IUnknownVtbl,
    /// Makes an object of the interface `iid` for the device, such as an
    /// [`IAudioClient`], in `*ppInterface`, which the caller releases.
    /// `HRESULT Activate(REFIID iid, DWORD dwClsCtx, PROPVARIANT
    /// *pActivationParams, void **ppInterface)`; the parameters are null
    /// for an `IAudioClient`, so `PROPVARIANT` is not declared.
    pub Activate: unsafe extern "system" fn(
        This: *mut IMMDevice,
        iid: *const GUID,
        dwClsCtx: u32,
        pActivationParams: *mut c_void,
        ppInterface: *mut *mut c_void,
    ) -> HRESULT,
}

/// A stream between a program and a device. `audioclient.h`.
#[repr(C)]
pub struct IAudioClient {
    /// The object's methods.
    pub lpVtbl: *const IAudioClientVtbl,
}

/// [`IAudioClient`]'s methods, up to the last one called.
#[repr(C)]
pub struct IAudioClientVtbl {
    /// `IUnknown`'s.
    pub base: IUnknownVtbl,
    /// Sets the stream up, once: its sharing mode, flags such as
    /// [`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`], its buffer's length in 100 ns
    /// units (the system can make it longer), the period (0 in shared
    /// mode), the format, and the audio session (null for the program's
    /// own). `HRESULT Initialize(AUDCLNT_SHAREMODE ShareMode, DWORD
    /// StreamFlags, REFERENCE_TIME hnsBufferDuration, REFERENCE_TIME
    /// hnsPeriodicity, const WAVEFORMATEX *pFormat, LPCGUID
    /// AudioSessionGuid)`
    pub Initialize: unsafe extern "system" fn(
        This: *mut IAudioClient,
        ShareMode: i32,
        StreamFlags: u32,
        hnsBufferDuration: REFERENCE_TIME,
        hnsPeriodicity: REFERENCE_TIME,
        pFormat: *const WAVEFORMATEX,
        AudioSessionGuid: *const GUID,
    ) -> HRESULT,
    /// Gives the frames the buffer holds. `HRESULT GetBufferSize(UINT32
    /// *pNumBufferFrames)`
    pub GetBufferSize:
        unsafe extern "system" fn(This: *mut IAudioClient, pNumBufferFrames: *mut u32) -> HRESULT,
    /// `GetStreamLatency`, which nothing here calls.
    pub GetStreamLatency: usize,
    /// Gives the frames in the buffer that the device has not taken yet.
    /// `HRESULT GetCurrentPadding(UINT32 *pNumPaddingFrames)`
    pub GetCurrentPadding:
        unsafe extern "system" fn(This: *mut IAudioClient, pNumPaddingFrames: *mut u32) -> HRESULT,
    /// `IsFormatSupported`, which nothing here calls.
    pub IsFormatSupported: usize,
    /// `GetMixFormat`, which nothing here calls.
    pub GetMixFormat: usize,
    /// `GetDevicePeriod`, which nothing here calls.
    pub GetDevicePeriod: usize,
    /// Starts the stream. `HRESULT Start(void)`
    pub Start: unsafe extern "system" fn(This: *mut IAudioClient) -> HRESULT,
    /// Stops the stream, which keeps what is in its buffer. `HRESULT
    /// Stop(void)`
    pub Stop: unsafe extern "system" fn(This: *mut IAudioClient) -> HRESULT,
    /// `Reset`, which nothing here calls.
    pub Reset: usize,
    /// Sets the event that the system signals when the buffer has room,
    /// with [`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`]. The event must outlive
    /// the stream. `HRESULT SetEventHandle(HANDLE eventHandle)`
    pub SetEventHandle:
        unsafe extern "system" fn(This: *mut IAudioClient, eventHandle: HANDLE) -> HRESULT,
    /// Gives another interface of the stream, such as an
    /// [`IAudioRenderClient`], in `*ppv`, which the caller releases.
    /// `HRESULT GetService(REFIID riid, void **ppv)`
    pub GetService: unsafe extern "system" fn(
        This: *mut IAudioClient,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT,
}

/// Writes to a stream's buffer. `audioclient.h`.
#[repr(C)]
pub struct IAudioRenderClient {
    /// The object's methods.
    pub lpVtbl: *const IAudioRenderClientVtbl,
}

/// [`IAudioRenderClient`]'s methods.
#[repr(C)]
pub struct IAudioRenderClientVtbl {
    /// `IUnknown`'s.
    pub base: IUnknownVtbl,
    /// Gives, in `*ppData`, room in the buffer for `NumFramesRequested`
    /// frames, at most the buffer's size less its padding, to write before
    /// `ReleaseBuffer`. `HRESULT GetBuffer(UINT32 NumFramesRequested, BYTE
    /// **ppData)`
    pub GetBuffer: unsafe extern "system" fn(
        This: *mut IAudioRenderClient,
        NumFramesRequested: u32,
        ppData: *mut *mut u8,
    ) -> HRESULT,
    /// Hands the frames written since `GetBuffer` to the stream; `dwFlags`
    /// is 0, or `AUDCLNT_BUFFERFLAGS_SILENT` to play silence instead.
    /// `HRESULT ReleaseBuffer(UINT32 NumFramesWritten, DWORD dwFlags)`
    pub ReleaseBuffer: unsafe extern "system" fn(
        This: *mut IAudioRenderClient,
        NumFramesWritten: u32,
        dwFlags: u32,
    ) -> HRESULT,
}

/// The size of a table of `methods` function pointers.
const fn vtable(methods: usize) -> usize {
    methods * size_of::<usize>()
}

const _: () = assert!(size_of::<IUnknownVtbl>() == vtable(3));
const _: () = assert!(size_of::<IMMDeviceEnumeratorVtbl>() == vtable(5));
const _: () = assert!(size_of::<IMMDeviceVtbl>() == vtable(4));
const _: () = assert!(size_of::<IAudioClientVtbl>() == vtable(15));
const _: () = assert!(offset_of!(IAudioClientVtbl, GetService) == vtable(14));
const _: () = assert!(size_of::<IAudioRenderClientVtbl>() == vtable(5));
