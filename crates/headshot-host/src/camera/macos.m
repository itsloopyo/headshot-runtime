// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The camera on macOS, through AVFoundation, for camera/native.rs: the cameras there are, one
// camera's formats, and its frames' luma planes as they come.
//
// Frames are asked for as full-range NV12, whose first plane is the luma the tracker reads, so
// nothing is converted on the way.

#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>

typedef struct {
    uint32_t width;
    uint32_t height;
    double fps;
} hs_format;

/// A frame's luma: `height` rows of `width` bytes, `stride` bytes apart, and how long ago it was
/// captured. The pointer is good only during the call.
typedef void (*hs_frame_fn)(void *ctx, const uint8_t *luma, size_t stride, uint32_t width, uint32_t height, int64_t age_ns);
/// The camera stopped giving frames, and why.
typedef void (*hs_ended_fn)(void *ctx, const char *message);

static char *copy(NSString *s) {
    return strdup(s.UTF8String ?: "");
}

void hs_free(char *s) {
    free(s);
}

// (Asked of the system as it runs, not with @available: that calls into the C compiler's own
// runtime library, which a Rust program is not linked with.)
static BOOL systemAtLeast(NSInteger major, NSInteger minor) {
    return [NSProcessInfo.processInfo isOperatingSystemAtLeastVersion:(NSOperatingSystemVersion){major, minor, 0}];
}

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
#pragma clang diagnostic ignored "-Wdeprecated-declarations"

static NSArray<AVCaptureDevice *> *devices(void) {
    NSMutableArray<AVCaptureDeviceType> *types = [NSMutableArray arrayWithObject:AVCaptureDeviceTypeBuiltInWideAngleCamera];
    if (systemAtLeast(14, 0)) {
        [types addObject:AVCaptureDeviceTypeExternal];
        // (A phone as a webcam, which the system lists only for an app whose Info.plist asks for it.)
        [types addObject:AVCaptureDeviceTypeContinuityCamera];
    } else {
        [types addObject:AVCaptureDeviceTypeExternalUnknown];
    }
    return [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:types mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionUnspecified].devices;
}

/// NULL when this process may use the camera (asking the player first, if they have not been
/// asked); otherwise why not.
char *hs_authorize(void) {
    @autoreleasepool {
        AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
        if (status == AVAuthorizationStatusNotDetermined) {
            dispatch_semaphore_t answered = dispatch_semaphore_create(0);
            __block BOOL allowed = NO;
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo
                                     completionHandler:^(BOOL granted) {
                                         allowed = granted;
                                         dispatch_semaphore_signal(answered);
                                     }];
            dispatch_semaphore_wait(answered, DISPATCH_TIME_FOREVER);
            status = allowed ? AVAuthorizationStatusAuthorized : AVAuthorizationStatusDenied;
        }
        if (status == AVAuthorizationStatusAuthorized) return NULL;
        return copy(status == AVAuthorizationStatusRestricted
                        ? @"this Mac does not let apps use the camera (it is restricted, as by a device policy)"
                        : @"the app has not been let use the camera: allow it in System Settings > Privacy & Security > Camera. An app started from a terminal is asking for that terminal");
    }
}

/// Whether the app's bundle says why it uses the camera (NSCameraUsageDescription). Without it,
/// macOS ends the process the moment it asks for the camera.
int hs_usage_described(void) {
    @autoreleasepool {
        if (![[[[NSBundle mainBundle] bundlePath] pathExtension] isEqualToString:@"app"]) return 1;
        id text = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"NSCameraUsageDescription"];
        return [text isKindOfClass:[NSString class]] && [(NSString *)text length] > 0;
    }
}

/// The cameras as JSON: [{"id": ..., "label": ...}], the system's default camera first.
char *hs_cameras(void) {
    @autoreleasepool {
        AVCaptureDevice *first = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
        NSMutableArray *list = [NSMutableArray array];
        if (first) [list addObject:@{@"id" : first.uniqueID, @"label" : first.localizedName}];
        for (AVCaptureDevice *d in devices()) {
            if (first && [d.uniqueID isEqualToString:first.uniqueID]) continue;
            [list addObject:@{@"id" : d.uniqueID, @"label" : d.localizedName}];
        }
        NSData *json = [NSJSONSerialization dataWithJSONObject:list options:0 error:nil];
        return copy([[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding]);
    }
}

@interface HSCamera : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate>
@property(nonatomic, strong) AVCaptureDevice *device;
/// One entry for each frame rate range of each of the camera's formats.
@property(nonatomic, strong) NSMutableArray<AVCaptureDeviceFormat *> *formats;
@property(nonatomic, strong) NSMutableArray<AVFrameRateRange *> *ranges;
@property(nonatomic, strong) AVCaptureSession *session;
@property(nonatomic, strong) AVCaptureVideoDataOutput *output;
@property(nonatomic, strong) dispatch_queue_t queue;
@property(nonatomic, strong) NSMutableArray *observers;
@property(nonatomic, assign) hs_frame_fn onFrame;
@property(nonatomic, assign) hs_ended_fn onEnded;
@property(nonatomic, assign) void *ctx;
/// Set on the queue: once closed, no callback is made.
@property(nonatomic, assign) BOOL closed;
/// Set on the queue: the end is told of once.
@property(nonatomic, assign) BOOL over;
@end

@implementation HSCamera

- (void)captureOutput:(AVCaptureOutput *)output didOutputSampleBuffer:(CMSampleBufferRef)sample fromConnection:(AVCaptureConnection *)connection {
    if (self.closed || self.over) return;
    CVImageBufferRef pixels = CMSampleBufferGetImageBuffer(sample);
    if (!pixels) return;
    // The frame's time is on the session's clock; its age is taken on the host's.
    CMClockRef host = CMClockGetHostTimeClock();
    CMTime stamp = CMSampleBufferGetPresentationTimeStamp(sample);
    CMClockRef clock = systemAtLeast(12, 3) ? self.session.synchronizationClock : self.session.masterClock;
    if (clock && clock != host) stamp = CMSyncConvertTime(stamp, clock, host);
    double age = CMTimeGetSeconds(CMTimeSubtract(CMClockGetTime(host), stamp));
    // (A stamp that is no time, or a little ahead of now, counts as now. A late one is said as late as it is, however
    // late: the tracker lets go of frames too old to show the head as it is.)
    int64_t age_ns = isfinite(age) && age > 0 ? (int64_t)(fmin(age, 3600) * 1e9) : 0;
    if (CVPixelBufferLockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) return;
    BOOL planar = CVPixelBufferIsPlanar(pixels);
    const uint8_t *luma = planar ? CVPixelBufferGetBaseAddressOfPlane(pixels, 0) : NULL;
    if (luma) {
        self.onFrame(self.ctx, luma, CVPixelBufferGetBytesPerRowOfPlane(pixels, 0), (uint32_t)CVPixelBufferGetWidthOfPlane(pixels, 0), (uint32_t)CVPixelBufferGetHeightOfPlane(pixels, 0), age_ns);
    }
    CVPixelBufferUnlockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly);
    if (!luma) [self ended:@"the camera gave a frame that is not the planar picture asked of it"];
}

- (void)ended:(NSString *)why {
    dispatch_async(self.queue, ^{
        if (self.closed || self.over) return;
        self.over = YES;
        self.onEnded(self.ctx, why.UTF8String);
    });
}

@end

/// Opens the camera with this id, or the system's default for NULL, without starting it.
void *hs_open(const char *id, char **error) {
    @autoreleasepool {
        @try {
            AVCaptureDevice *device = id ? [AVCaptureDevice deviceWithUniqueID:@(id)] : [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
            if (!device) {
                *error = copy(id ? [NSString stringWithFormat:@"camera %s is not among the cameras there are now", id] : @"this Mac has no camera");
                return NULL;
            }
            HSCamera *camera = [HSCamera new];
            camera.device = device;
            camera.formats = [NSMutableArray array];
            camera.ranges = [NSMutableArray array];
            for (AVCaptureDeviceFormat *format in device.formats) {
                if (CMFormatDescriptionGetMediaType(format.formatDescription) != kCMMediaType_Video) continue;
                for (AVFrameRateRange *range in format.videoSupportedFrameRateRanges) {
                    [camera.formats addObject:format];
                    [camera.ranges addObject:range];
                }
            }
            return (__bridge_retained void *)camera;
        } @catch (NSException *e) {
            // (Nothing Objective-C throws is let out into the Rust that called.)
            *error = copy([NSString stringWithFormat:@"the camera did not open: %@", e.reason ?: e.name]);
            return NULL;
        }
    }
}

char *hs_label(void *handle) {
    return copy(((__bridge HSCamera *)handle).device.localizedName);
}

char *hs_id(void *handle) {
    return copy(((__bridge HSCamera *)handle).device.uniqueID);
}

size_t hs_format_count(void *handle) {
    return ((__bridge HSCamera *)handle).formats.count;
}

void hs_format_at(void *handle, size_t i, hs_format *out) {
    HSCamera *camera = (__bridge HSCamera *)handle;
    CMVideoDimensions size = CMVideoFormatDescriptionGetDimensions(camera.formats[i].formatDescription);
    out->width = (uint32_t)size.width;
    out->height = (uint32_t)size.height;
    out->fps = camera.ranges[i].maxFrameRate;
}

/// Starts the camera in format `i` of its list. NULL when it started; otherwise why it did not.
char *hs_start(void *handle, size_t i, hs_frame_fn onFrame, hs_ended_fn onEnded, void *ctx) {
    @autoreleasepool {
        HSCamera *camera = (__bridge HSCamera *)handle;
        AVCaptureDevice *device = camera.device;
        @try {
            NSError *error = nil;
            AVCaptureDeviceInput *input = [AVCaptureDeviceInput deviceInputWithDevice:device error:&error];
            if (!input) return copy([NSString stringWithFormat:@"the camera %@ did not open: %@", device.localizedName, error.localizedDescription]);
            AVCaptureSession *session = [AVCaptureSession new];
            AVCaptureVideoDataOutput *output = [AVCaptureVideoDataOutput new];
            output.videoSettings = @{(id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)};
            // A frame that comes while the last is still being copied is let go, not queued.
            output.alwaysDiscardsLateVideoFrames = YES;
            camera.queue = dispatch_queue_create("headshot.camera", dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INTERACTIVE, 0));
            camera.onFrame = onFrame;
            camera.onEnded = onEnded;
            camera.ctx = ctx;
            [output setSampleBufferDelegate:camera queue:camera.queue];
            // (Held before the session starts, as the capture queue reads the session's clock from the first frame.)
            camera.session = session;
            camera.output = output;
            [session beginConfiguration];
            if (![session canAddInput:input] || ![session canAddOutput:output]) {
                [session commitConfiguration];
                return copy([NSString stringWithFormat:@"the camera %@ could not be read from", device.localizedName]);
            }
            [session addInput:input];
            [session addOutput:output];
            // The picture as the camera sees it, never as a mirror shows it: the tracker's left is the camera's.
            AVCaptureConnection *connection = [output connectionWithMediaType:AVMediaTypeVideo];
            if (connection.supportsVideoMirroring) {
                connection.automaticallyAdjustsVideoMirroring = NO;
                connection.videoMirrored = NO;
            }
            [session commitConfiguration];
            // The camera is held while the session starts, so that the session does not change its format.
            if (![device lockForConfiguration:&error]) return copy([NSString stringWithFormat:@"the camera %@ could not be set up: %@", device.localizedName, error.localizedDescription]);
            @try {
                device.activeFormat = camera.formats[i];
                device.activeVideoMinFrameDuration = camera.ranges[i].minFrameDuration;
                device.activeVideoMaxFrameDuration = camera.ranges[i].minFrameDuration;
                [session startRunning];
            } @finally {
                [device unlockForConfiguration];
            }
            if (!session.running) return copy([NSString stringWithFormat:@"the camera %@ did not start", device.localizedName]);
            __weak HSCamera *weak = camera;
            NSNotificationCenter *centre = NSNotificationCenter.defaultCenter;
            camera.observers = [NSMutableArray array];
            [camera.observers addObject:[centre addObserverForName:AVCaptureSessionRuntimeErrorNotification
                                                            object:session
                                                             queue:nil
                                                        usingBlock:^(NSNotification *note) {
                                                            NSError *e = note.userInfo[AVCaptureSessionErrorKey];
                                                            [weak ended:[NSString stringWithFormat:@"the camera stopped: %@", e.localizedDescription ?: @"an error it did not name"]];
                                                        }]];
            [camera.observers addObject:[centre addObserverForName:AVCaptureDeviceWasDisconnectedNotification
                                                            object:device
                                                             queue:nil
                                                        usingBlock:^(__unused NSNotification *note) {
                                                            [weak ended:@"the camera was unplugged"];
                                                        }]];
            return NULL;
        } @catch (NSException *e) {
            return copy([NSString stringWithFormat:@"the camera %@ did not start: %@", device.localizedName, e.reason ?: e.name]);
        }
    }
}

/// Stops the camera and lets it go. No callback is made once this returns.
void hs_close(void *handle) {
    @autoreleasepool {
        HSCamera *camera = (__bridge_transfer HSCamera *)handle;
        for (id observer in camera.observers) [NSNotificationCenter.defaultCenter removeObserver:observer];
        if (camera.queue) {
            dispatch_sync(camera.queue, ^{
                camera.closed = YES;
            });
        }
        @try {
            [camera.output setSampleBufferDelegate:nil queue:NULL];
            [camera.session stopRunning];
        } @catch (NSException *e) {
            // (It is being let go either way.)
        }
    }
}

#pragma clang diagnostic pop
