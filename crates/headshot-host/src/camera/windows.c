// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The camera on Windows, through Media Foundation, for camera/native.rs: the cameras there are,
// one camera's formats, and its frames' luma planes as they come. The same C functions as
// camera/macos.m.
//
// A camera that gives full-range NV12 or YUY2 is read as it gives it, the luma taken from its
// first plane or from every other byte. Other formats are asked of the source reader as
// full-range NV12, which its video processor converts to. That processor also holds the frame
// rate it is given: a LifeCam Studio that slowed to 15 frames a second in a dim room came out
// of it at 30, each frame twice, the copies stamped 33 ms apart.

#define WIN32_LEAN_AND_MEAN
#define COBJMACROS
#include <windows.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    uint32_t width;
    uint32_t height;
    double fps;
} hs_format;

typedef void (*hs_frame_fn)(void *ctx, const uint8_t *luma, size_t stride, uint32_t width, uint32_t height, int64_t age_ns);
typedef void (*hs_ended_fn)(void *ctx, const char *message);

#define STREAM ((DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM)

void hs_free(char *s) {
    free(s);
}

static char *format(const char *fmt, ...) {
    va_list args;
    va_start(args, fmt);
    int n = _vscprintf(fmt, args);
    va_end(args);
    char *s = malloc((size_t)n + 1);
    va_start(args, fmt);
    vsnprintf(s, (size_t)n + 1, fmt, args);
    va_end(args);
    return s;
}

static char *utf8(const wchar_t *w) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    char *s = malloc(n > 0 ? (size_t)n : 1);
    if (n <= 0 || !WideCharToMultiByte(CP_UTF8, 0, w, -1, s, n, NULL, NULL)) s[0] = 0;
    return s;
}

/// What went wrong, in words: Windows' own for the error, or this file's where they say more.
static char *failed(const char *what, HRESULT hr) {
    switch (hr) {
    case E_ACCESSDENIED:
        return format("%s: access to the camera was denied. Check that Settings > Privacy & security > Camera lets apps, desktop apps too, use the camera", what);
    case MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED:
        return format("%s: the camera was unplugged", what);
    case MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED:
        return format("%s: another app took the camera", what);
    }
    // Media Foundation's own errors are worded in mferror.dll, the rest in the system's table.
    static INIT_ONCE once = INIT_ONCE_STATIC_INIT;
    static HMODULE words_of_mf;
    BOOL pending;
    if (InitOnceBeginInitialize(&once, 0, &pending, NULL) && pending) {
        words_of_mf = LoadLibraryExW(L"mferror.dll", NULL, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
        InitOnceComplete(&once, 0, NULL);
    }
    DWORD flags = FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS | (words_of_mf ? FORMAT_MESSAGE_FROM_HMODULE : 0);
    wchar_t *text = NULL;
    DWORD n = FormatMessageW(flags, words_of_mf, (DWORD)hr, 0, (wchar_t *)&text, 0, NULL);
    while (n > 0 && (text[n - 1] == L'\r' || text[n - 1] == L'\n' || text[n - 1] == L' ' || text[n - 1] == L'.')) text[--n] = 0;
    char *words = n > 0 ? utf8(text) : NULL;
    LocalFree(text);
    char *s = words ? format("%s: %s (0x%08lX)", what, words, (unsigned long)hr) : format("%s (0x%08lX)", what, (unsigned long)hr);
    free(words);
    return s;
}

/// Media Foundation started, and COM on the calling thread. Each is left up for the life of the
/// process: the objects made here are used from this thread across calls.
static HRESULT ready(void) {
    static __declspec(thread) BOOL com;
    if (!com) {
        HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
        // (A thread already in a single-threaded apartment keeps it, and COM is up on it.)
        if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) return hr;
        com = TRUE;
    }
    static INIT_ONCE once = INIT_ONCE_STATIC_INIT;
    static HRESULT started;
    BOOL pending;
    if (!InitOnceBeginInitialize(&once, 0, &pending, NULL)) return HRESULT_FROM_WIN32(GetLastError());
    if (pending) {
        started = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
        InitOnceComplete(&once, 0, NULL);
    }
    return started;
}

/// Media Foundation's work queues into the multimedia class scheduler's capture class: every
/// queue in the process, so only a program that is the tracker alone asks it. On a machine whose
/// cores were all busy, a LifeCam Studio's frames came 35 to 36 ms after their stamp at the
/// median and 36 to 38 ms at the 90th percentile with this, 46 to 81 and 73 to 186 ms without.
/// A refusal leaves the queues as they would be without it, and is returned.
HRESULT hs_capture_queues(void) {
    HRESULT hr = ready();
    if (FAILED(hr)) return hr;
    DWORD task = 0;
    return MFRegisterPlatformWithMMCSS(L"Capture", &task, 0);
}

/// The video capture devices, in the order Windows lists them.
static HRESULT devices(IMFActivate ***list, UINT32 *count) {
    IMFAttributes *attributes = NULL;
    HRESULT hr = MFCreateAttributes(&attributes, 1);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetGUID(attributes, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID);
    if (SUCCEEDED(hr)) hr = MFEnumDeviceSources(attributes, list, count);
    if (attributes) IMFAttributes_Release(attributes);
    return hr;
}

static void release_devices(IMFActivate **list, UINT32 count) {
    for (UINT32 i = 0; i < count; i++) IMFActivate_Release(list[i]);
    CoTaskMemFree(list);
}

static HRESULT device_string(IMFActivate *device, REFGUID key, char **out) {
    wchar_t *w = NULL;
    UINT32 n;
    HRESULT hr = IMFActivate_GetAllocatedString(device, key, &w, &n);
    if (FAILED(hr)) return hr;
    *out = utf8(w);
    CoTaskMemFree(w);
    return S_OK;
}

/// NULL: Windows asks the player nothing before an app opens the camera. An opening that fails
/// with E_ACCESSDENIED says where the privacy setting is.
char *hs_authorize(void) {
    return NULL;
}

static void append_json(char **out, size_t *len, const char *s) {
    size_t room = *len + strlen(s) * 6 + 3;
    *out = realloc(*out, room);
    char *p = *out + *len;
    *p++ = '"';
    for (const unsigned char *c = (const unsigned char *)s; *c; c++) {
        if (*c == '"' || *c == '\\') {
            *p++ = '\\';
            *p++ = (char)*c;
        } else if (*c < 0x20) {
            p += snprintf(p, 7, "\\u%04x", *c);
        } else {
            *p++ = (char)*c;
        }
    }
    *p++ = '"';
    *p = 0;
    *len = (size_t)(p - *out);
}

static void append(char **out, size_t *len, const char *s) {
    size_t n = strlen(s);
    *out = realloc(*out, *len + n + 1);
    memcpy(*out + *len, s, n + 1);
    *len += n;
}

/// The cameras as JSON: [{"id": ..., "label": ...}] in the order Windows lists them, the first
/// being the one opened when none is named; or {"error": ...}. The id is the device's symbolic
/// link.
char *hs_cameras(void) {
    HRESULT hr = ready();
    IMFActivate **list = NULL;
    UINT32 count = 0;
    if (SUCCEEDED(hr)) hr = devices(&list, &count);
    char *out = NULL;
    size_t len = 0;
    append(&out, &len, "[");
    for (UINT32 i = 0; i < count && SUCCEEDED(hr); i++) {
        char *id = NULL, *label = NULL;
        hr = device_string(list[i], &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &id);
        if (SUCCEEDED(hr)) hr = device_string(list[i], &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &label);
        if (SUCCEEDED(hr)) {
            append(&out, &len, i ? ",{\"id\":" : "{\"id\":");
            append_json(&out, &len, id);
            append(&out, &len, ",\"label\":");
            append_json(&out, &len, label);
            append(&out, &len, "}");
        }
        free(id);
        free(label);
    }
    append(&out, &len, "]");
    if (list) release_devices(list, count);
    if (FAILED(hr)) {
        char *why = failed("the cameras could not be listed", hr);
        len = 0;
        append(&out, &len, "{\"error\":");
        append_json(&out, &len, why);
        append(&out, &len, "}");
        free(why);
    }
    return out;
}

typedef struct {
    IMFSourceReaderCallback callback;
    volatile LONG refs;
    /// Held by the reader's callbacks and by hs_close, so that none calls out once closed.
    CRITICAL_SECTION lock;
    /// Held while the next frame is asked for, and by hs_close as it takes the reader away.
    CRITICAL_SECTION reader_lock;
    IMFMediaSource *source;
    IMFSourceReader *reader;
    char *id;
    char *label;
    /// The camera's own formats, and the formats said of them.
    IMFMediaType **types;
    hs_format *formats;
    size_t count;
    hs_frame_fn on_frame;
    hs_ended_fn on_ended;
    void *ctx;
    /// The picture the reader gives: its size, and its rows' stride where its buffers do not
    /// say their own.
    uint32_t width;
    uint32_t height;
    LONG stride;
    /// The reader gives YUY2, whose luma is every other byte, gathered into `luma`.
    BOOL yuy2;
    BYTE *luma;
    BOOL closed;
    BOOL over;
} camera;

static camera *of(IMFSourceReaderCallback *callback) {
    return (camera *)callback;
}

static HRESULT STDMETHODCALLTYPE query_interface(IMFSourceReaderCallback *self, REFIID iid, void **out) {
    if (IsEqualIID(iid, &IID_IUnknown) || IsEqualIID(iid, &IID_IMFSourceReaderCallback)) {
        *out = self;
        IMFSourceReaderCallback_AddRef(self);
        return S_OK;
    }
    *out = NULL;
    return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE add_ref(IMFSourceReaderCallback *self) {
    return (ULONG)InterlockedIncrement(&of(self)->refs);
}

static ULONG STDMETHODCALLTYPE release(IMFSourceReaderCallback *self) {
    camera *c = of(self);
    LONG refs = InterlockedDecrement(&c->refs);
    if (refs == 0) {
        for (size_t i = 0; i < c->count; i++) IMFMediaType_Release(c->types[i]);
        free(c->types);
        free(c->formats);
        free(c->id);
        free(c->label);
        free(c->luma);
        DeleteCriticalSection(&c->lock);
        DeleteCriticalSection(&c->reader_lock);
        free(c);
    }
    return (ULONG)refs;
}

/// Told once, with the lock held.
static void end(camera *c, char *why) {
    if (!c->over) {
        c->over = TRUE;
        c->on_ended(c->ctx, why);
    }
    free(why);
}

/// A size or ratio, two numbers in one attribute (mfapi.h's MFGetAttributeSize is C++ only).
static HRESULT pair(IMFMediaType *type, REFGUID key, UINT32 *high, UINT32 *low) {
    UINT64 both;
    HRESULT hr = IMFMediaType_GetUINT64(type, key, &both);
    if (SUCCEEDED(hr)) {
        *high = (UINT32)(both >> 32);
        *low = (UINT32)both;
    }
    return hr;
}

static HRESULT copy_item(IMFMediaType *from, IMFMediaType *to, REFGUID key) {
    UINT64 value;
    HRESULT hr = IMFMediaType_GetUINT64(from, key, &value);
    return SUCCEEDED(hr) ? IMFMediaType_SetUINT64(to, key, value) : hr;
}

/// Whether the type is full-range NV12 or YUY2, which is read as it comes, and which.
static BOOL readable(IMFMediaType *type, GUID *subtype) {
    UINT32 range;
    return SUCCEEDED(IMFMediaType_GetGUID(type, &MF_MT_SUBTYPE, subtype)) && (IsEqualGUID(subtype, &MFVideoFormat_NV12) || IsEqualGUID(subtype, &MFVideoFormat_YUY2)) &&
           SUCCEEDED(IMFMediaType_GetUINT32(type, &MF_MT_VIDEO_NOMINAL_RANGE, &range)) && range == MFNominalRange_0_255;
}

/// The size and stride of the picture the reader now gives, which must be full-range NV12 or
/// YUY2.
static HRESULT read_output(camera *c) {
    IMFMediaType *type = NULL;
    HRESULT hr = IMFSourceReader_GetCurrentMediaType(c->reader, STREAM, &type);
    if (FAILED(hr)) return hr;
    GUID subtype;
    UINT32 width = 0, height = 0, stride = 0;
    if (!readable(type, &subtype)) hr = MF_E_INVALIDMEDIATYPE;
    if (SUCCEEDED(hr)) hr = pair(type, &MF_MT_FRAME_SIZE, &width, &height);
    if (SUCCEEDED(hr) && FAILED(IMFMediaType_GetUINT32(type, &MF_MT_DEFAULT_STRIDE, &stride))) {
        LONG computed;
        hr = MFGetStrideForBitmapInfoHeader(subtype.Data1, width, &computed);
        stride = (UINT32)computed;
    }
    IMFMediaType_Release(type);
    if (SUCCEEDED(hr)) {
        BOOL yuy2 = IsEqualGUID(&subtype, &MFVideoFormat_YUY2);
        if (yuy2) c->luma = realloc(c->luma, (size_t)width * height);
        c->width = width;
        c->height = height;
        c->stride = (LONG)stride;
        c->yuy2 = yuy2;
    }
    return hr;
}

/// Hands the picture's luma to the sink: as it lies for NV12, gathered from every other byte
/// for YUY2.
static void hand(camera *c, const BYTE *picture, LONG pitch, int64_t age_ns) {
    if (!c->yuy2) {
        c->on_frame(c->ctx, picture, (size_t)pitch, c->width, c->height, age_ns);
        return;
    }
    for (uint32_t y = 0; y < c->height; y++) {
        const BYTE *row = picture + (size_t)y * (size_t)pitch;
        BYTE *out = c->luma + (size_t)y * c->width;
        for (uint32_t x = 0; x < c->width; x++) out[x] = row[2 * x];
    }
    c->on_frame(c->ctx, c->luma, c->width, c->width, c->height, age_ns);
}

/// Hands the sample's luma to the sink. NULL when it was handed over; otherwise why not.
static char *deliver(camera *c, IMFSample *sample, LONGLONG timestamp) {
    // The sample time is on Media Foundation's system clock (MFGetSystemTime, in 100 ns, read
    // off the performance counter). The device's own stamp (MFSampleExtension_DeviceTimestamp)
    // is not used: the SDK has it as the stamp before it is put on that clock, and a LifeCam
    // Studio gave no usable one on some of its frames.
    LONGLONG age = MFGetSystemTime() - timestamp;
    // (A stamp a little ahead of now counts as now. A late one is said as late as it is: the
    // tracker lets go of frames too old to show the head as it is.)
    int64_t age_ns = age > 0 ? (age > 36000000000LL ? 3600000000000LL : age * 100) : 0;
    IMFMediaBuffer *buffer = NULL;
    HRESULT hr = IMFSample_ConvertToContiguousBuffer(sample, &buffer);
    if (FAILED(hr)) return failed("a frame from the camera could not be read", hr);
    char *why = NULL;
    // The bytes a row of the picture takes.
    LONG row = (LONG)c->width * (c->yuy2 ? 2 : 1);
    // (IMF2DBuffer2, for the buffer's length: a frame smaller than its media type said, with no change of type told,
    // would otherwise be read past its end.)
    IMF2DBuffer2 *planes = NULL;
    if (SUCCEEDED(IMFMediaBuffer_QueryInterface(buffer, &IID_IMF2DBuffer2, (void **)&planes))) {
        BYTE *picture, *start;
        LONG pitch;
        DWORD length;
        hr = IMF2DBuffer2_Lock2DSize(planes, MF2DBuffer_LockFlags_Read, &picture, &pitch, &start, &length);
        if (FAILED(hr)) {
            why = failed("a frame from the camera could not be read", hr);
        } else {
            if (pitch < row) {
                why = format("the camera gave a frame whose rows are %ld bytes apart, for rows of %ld bytes", pitch, row);
            } else if (c->height == 0 || picture < start || (uint64_t)(picture - start) + (uint64_t)pitch * (c->height - 1) + (uint64_t)row > (uint64_t)length) {
                why = format("the camera gave a frame of %lu bytes, short of a %ux%u picture with rows %ld bytes apart", (unsigned long)length, c->width, c->height, pitch);
            } else {
                hand(c, picture, pitch, age_ns);
            }
            IMF2DBuffer2_Unlock2D(planes);
        }
        IMF2DBuffer2_Release(planes);
    } else {
        BYTE *data;
        DWORD length;
        hr = IMFMediaBuffer_Lock(buffer, &data, NULL, &length);
        if (FAILED(hr)) {
            why = failed("a frame from the camera could not be read", hr);
        } else {
            if (c->stride < row || c->height == 0 || (uint64_t)length < (uint64_t)c->stride * (c->height - 1) + (uint64_t)row) {
                why = format("the camera gave a frame of %lu bytes, short of a %ux%u picture with rows %ld bytes apart", (unsigned long)length, c->width, c->height, c->stride);
            } else {
                hand(c, data, c->stride, age_ns);
            }
            IMFMediaBuffer_Unlock(buffer);
        }
    }
    IMFMediaBuffer_Release(buffer);
    return why;
}

static HRESULT read_sample(IMFSourceReaderCallback *self, HRESULT status, DWORD stream, DWORD flags, LONGLONG timestamp, IMFSample *sample) {
    (void)stream;
    camera *c = of(self);
    EnterCriticalSection(&c->lock);
    if (c->closed || c->over || !c->on_ended) {
        LeaveCriticalSection(&c->lock);
        return S_OK;
    }
    if (FAILED(status)) {
        end(c, failed("the camera stopped", status));
    } else if (flags & MF_SOURCE_READERF_ERROR) {
        end(c, format("the camera stopped: its reader failed"));
    } else if (flags & MF_SOURCE_READERF_ENDOFSTREAM) {
        end(c, format("the camera stopped giving frames"));
    } else {
        char *why = NULL;
        if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
            HRESULT hr = read_output(c);
            if (FAILED(hr)) why = failed("the camera changed its picture to one that cannot be read", hr);
        }
        // (No sample with a stream tick: a gap in the frames, read on from.)
        if (!why && sample) why = deliver(c, sample, timestamp);
        if (why) {
            end(c, why);
        } else {
            LeaveCriticalSection(&c->lock);
            // The next frame is asked for under the reader's own lock, not the sink's, which
            // on_event takes on the reader's threads while the reader may hold locks of its own.
            EnterCriticalSection(&c->reader_lock);
            HRESULT hr = c->reader ? IMFSourceReader_ReadSample(c->reader, STREAM, 0, NULL, NULL, NULL, NULL) : S_OK;
            LeaveCriticalSection(&c->reader_lock);
            if (FAILED(hr)) {
                EnterCriticalSection(&c->lock);
                if (!c->closed) end(c, failed("the camera's next frame could not be asked for", hr));
                LeaveCriticalSection(&c->lock);
            }
            return S_OK;
        }
    }
    LeaveCriticalSection(&c->lock);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE on_flush(IMFSourceReaderCallback *self, DWORD stream) {
    (void)self;
    (void)stream;
    return S_OK;
}

static HRESULT event_seen(IMFSourceReaderCallback *self, DWORD stream, IMFMediaEvent *event) {
    (void)stream;
    camera *c = of(self);
    MediaEventType type;
    HRESULT status;
    if (FAILED(IMFMediaEvent_GetType(event, &type)) || FAILED(IMFMediaEvent_GetStatus(event, &status))) return S_OK;
    char *why = NULL;
    if (type == MEVideoCaptureDeviceRemoved) {
        why = format("the camera was unplugged");
    } else if (type == MEVideoCaptureDevicePreempted) {
        why = format("another app took the camera");
    } else if (type == MEError || FAILED(status)) {
        why = failed("the camera stopped", FAILED(status) ? status : E_FAIL);
    }
    if (why) {
        EnterCriticalSection(&c->lock);
        // (Before hs_start there is no one to tell: a camera gone by then fails hs_start.)
        if (c->closed || !c->on_ended) {
            free(why);
        } else {
            end(c, why);
        }
        LeaveCriticalSection(&c->lock);
    }
    return S_OK;
}

// The camera is held for the rest of each callback once it has begun: hs_close, on another thread, may let the reader
// go while one runs, and with it the reader's hold on the camera, and read_sample takes the camera's lock again after
// it has let it go to ask for the next frame.
static HRESULT STDMETHODCALLTYPE on_read_sample(IMFSourceReaderCallback *self, HRESULT status, DWORD stream, DWORD flags, LONGLONG timestamp, IMFSample *sample) {
    IMFSourceReaderCallback_AddRef(self);
    HRESULT hr = read_sample(self, status, stream, flags, timestamp, sample);
    IMFSourceReaderCallback_Release(self);
    return hr;
}

static HRESULT STDMETHODCALLTYPE on_event(IMFSourceReaderCallback *self, DWORD stream, IMFMediaEvent *event) {
    IMFSourceReaderCallback_AddRef(self);
    HRESULT hr = event_seen(self, stream, event);
    IMFSourceReaderCallback_Release(self);
    return hr;
}

static IMFSourceReaderCallbackVtbl callbacks = {query_interface, add_ref, release, on_read_sample, on_flush, on_event};

static BOOL is(const GUID *a, const GUID *b) {
    return IsEqualGUID(a, b);
}

/// Formats read as they come before those the reader must convert or decode, so that where a
/// camera offers one size and rate both ways the tracker's rule, which takes the earlier of two
/// alike, does not spend the CPU on converting.
static int cost(IMFMediaType *type) {
    GUID subtype;
    if (readable(type, &subtype)) return 0;
    if (FAILED(IMFMediaType_GetGUID(type, &MF_MT_SUBTYPE, &subtype))) return 2;
    if (is(&subtype, &MFVideoFormat_MJPG) || is(&subtype, &MFVideoFormat_H264) || is(&subtype, &MFVideoFormat_HEVC)) return 2;
    return 1;
}

/// The reader's native formats with a size and a rate, cheapest first, else in the camera's
/// order.
static HRESULT list_formats(camera *c) {
    size_t room = 0;
    for (DWORD i = 0;; i++) {
        IMFMediaType *type = NULL;
        HRESULT hr = IMFSourceReader_GetNativeMediaType(c->reader, STREAM, i, &type);
        if (hr == MF_E_NO_MORE_TYPES) break;
        if (FAILED(hr)) return hr;
        UINT32 width, height, num, den;
        if (FAILED(pair(type, &MF_MT_FRAME_SIZE, &width, &height)) || FAILED(pair(type, &MF_MT_FRAME_RATE, &num, &den)) || den == 0) {
            IMFMediaType_Release(type);
            continue;
        }
        if (c->count == room) {
            room = room ? room * 2 : 16;
            c->types = realloc(c->types, room * sizeof *c->types);
            c->formats = realloc(c->formats, room * sizeof *c->formats);
        }
        int k = cost(type);
        size_t at = c->count;
        while (at > 0 && cost(c->types[at - 1]) > k) {
            c->types[at] = c->types[at - 1];
            c->formats[at] = c->formats[at - 1];
            at--;
        }
        c->types[at] = type;
        c->formats[at] = (hs_format){width, height, (double)num / den};
        c->count++;
    }
    return S_OK;
}

void hs_close(void *handle);

/// Opens the camera with this id, or the first Windows lists for NULL, without starting it.
void *hs_open(const char *id, char **error) {
    HRESULT hr = ready();
    if (FAILED(hr)) {
        *error = failed("Media Foundation did not start", hr);
        return NULL;
    }
    IMFActivate **list = NULL;
    UINT32 count = 0;
    hr = devices(&list, &count);
    if (FAILED(hr)) {
        *error = failed("the cameras could not be listed", hr);
        return NULL;
    }
    IMFActivate *device = NULL;
    char *device_id = NULL;
    char *label = NULL;
    for (UINT32 i = 0; i < count && !device && SUCCEEDED(hr); i++) {
        char *link = NULL;
        hr = device_string(list[i], &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &link);
        if (SUCCEEDED(hr) && (!id || strcmp(link, id) == 0)) {
            hr = device_string(list[i], &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &label);
            device = list[i];
            device_id = link;
        } else {
            free(link);
        }
    }
    if (FAILED(hr)) {
        release_devices(list, count);
        free(device_id);
        *error = failed("the cameras could not be listed", hr);
        return NULL;
    }
    if (!device) {
        release_devices(list, count);
        *error = id ? format("camera %s is not among the cameras there are now", id) : format("this computer has no camera");
        return NULL;
    }
    camera *c = calloc(1, sizeof *c);
    c->callback.lpVtbl = &callbacks;
    c->refs = 1;
    InitializeCriticalSection(&c->lock);
    InitializeCriticalSection(&c->reader_lock);
    c->id = device_id;
    c->label = label;
    hr = IMFActivate_ActivateObject(device, &IID_IMFMediaSource, (void **)&c->source);
    release_devices(list, count);
    if (FAILED(hr)) {
        char *what = format("the camera %s did not open", c->label);
        *error = failed(what, hr);
        free(what);
        hs_close(c);
        return NULL;
    }
    IMFAttributes *attributes = NULL;
    hr = MFCreateAttributes(&attributes, 2);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attributes, &MF_SOURCE_READER_ASYNC_CALLBACK, (IUnknown *)&c->callback);
    // (For the reader to convert to NV12 the formats not read as they come, which its plain
    // video processing does not do from YUY2.)
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUINT32(attributes, &MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, TRUE);
    if (SUCCEEDED(hr)) hr = MFCreateSourceReaderFromMediaSource(c->source, attributes, &c->reader);
    if (attributes) IMFAttributes_Release(attributes);
    if (SUCCEEDED(hr)) hr = list_formats(c);
    if (FAILED(hr)) {
        char *what = format("the camera %s could not be read from", c->label);
        *error = failed(what, hr);
        free(what);
        hs_close(c);
        return NULL;
    }
    return c;
}

char *hs_label(void *handle) {
    return _strdup(((camera *)handle)->label);
}

char *hs_id(void *handle) {
    return _strdup(((camera *)handle)->id);
}

size_t hs_format_count(void *handle) {
    return ((camera *)handle)->count;
}

void hs_format_at(void *handle, size_t i, hs_format *out) {
    *out = ((camera *)handle)->formats[i];
}

/// Starts the camera in format `i` of its list. NULL when it started; otherwise why it did not.
char *hs_start(void *handle, size_t i, hs_frame_fn on_frame, hs_ended_fn on_ended, void *ctx) {
    camera *c = handle;
    IMFMediaType *native = c->types[i];
    // The native type set on the reader is the camera's format, and its output until another
    // is set: the NV12 type after it, converted from it, for a format not read as it comes.
    HRESULT hr = IMFSourceReader_SetCurrentMediaType(c->reader, STREAM, NULL, native);
    IMFMediaType *output = NULL;
    GUID subtype;
    if (SUCCEEDED(hr) && !readable(native, &subtype)) hr = MFCreateMediaType(&output);
    if (output) {
        if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(output, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        if (SUCCEEDED(hr)) hr = IMFMediaType_SetGUID(output, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
        if (SUCCEEDED(hr)) hr = copy_item(native, output, &MF_MT_FRAME_SIZE);
        if (SUCCEEDED(hr)) hr = copy_item(native, output, &MF_MT_FRAME_RATE);
        // Full range, as macOS is asked for: unasked, the reader gave a LifeCam Studio's YUY2
        // pictures as luma from 16 to 235.
        if (SUCCEEDED(hr)) hr = IMFMediaType_SetUINT32(output, &MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_0_255);
        if (SUCCEEDED(hr)) hr = IMFSourceReader_SetCurrentMediaType(c->reader, STREAM, NULL, output);
        IMFMediaType_Release(output);
    }
    if (SUCCEEDED(hr)) hr = read_output(c);
    if (FAILED(hr)) {
        char *what = format("the camera %s could not be put in %ux%u at %.4g fps", c->label, c->formats[i].width, c->formats[i].height, c->formats[i].fps);
        char *why = failed(what, hr);
        free(what);
        return why;
    }
    EnterCriticalSection(&c->lock);
    c->on_frame = on_frame;
    c->on_ended = on_ended;
    c->ctx = ctx;
    LeaveCriticalSection(&c->lock);
    hr = IMFSourceReader_ReadSample(c->reader, STREAM, 0, NULL, NULL, NULL, NULL);
    if (FAILED(hr)) {
        char *what = format("the camera %s did not start", c->label);
        char *why = failed(what, hr);
        free(what);
        return why;
    }
    return NULL;
}

/// Stops the camera and lets it go. No callback is made once this returns.
void hs_close(void *handle) {
    camera *c = handle;
    EnterCriticalSection(&c->lock);
    c->closed = TRUE;
    LeaveCriticalSection(&c->lock);
    EnterCriticalSection(&c->reader_lock);
    IMFSourceReader *reader = c->reader;
    IMFMediaSource *source = c->source;
    c->reader = NULL;
    c->source = NULL;
    LeaveCriticalSection(&c->reader_lock);
    // (Outside the locks: the reader's threads may be waiting on them, to find it closed.)
    if (source) IMFMediaSource_Shutdown(source);
    if (reader) IMFSourceReader_Release(reader);
    if (source) IMFMediaSource_Release(source);
    IMFSourceReaderCallback_Release(&c->callback);
}
