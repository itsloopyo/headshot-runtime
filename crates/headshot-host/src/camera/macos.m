// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The camera on macOS, through AVFoundation, for camera/native.rs: the cameras there are, one
// camera's formats, and its frames' luma planes as they come. On an iPhone or iPad it is the same,
// with the front camera the default and its frames turned as the device is, so that the head is
// upright in them, as the tracker reads it. iOS 17 or later (build.rs sees to it).
//
// Frames are asked for as full-range NV12, whose first plane is the luma the tracker reads, so
// nothing is converted on the way.

#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#include <TargetConditionals.h>
#if !TARGET_OS_IPHONE
#import <CoreGraphics/CoreGraphics.h>
#endif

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
#if !TARGET_OS_IPHONE
static BOOL systemAtLeast(NSInteger major, NSInteger minor) {
    return [NSProcessInfo.processInfo isOperatingSystemAtLeastVersion:(NSOperatingSystemVersion){major, minor, 0}];
}
#endif

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
#pragma clang diagnostic ignored "-Wdeprecated-declarations"

static NSArray<AVCaptureDevice *> *devices(void) {
#if TARGET_OS_IPHONE
    NSArray<AVCaptureDeviceType> *types = @[ AVCaptureDeviceTypeBuiltInWideAngleCamera ];
#else
    NSMutableArray<AVCaptureDeviceType> *types = [NSMutableArray arrayWithObject:AVCaptureDeviceTypeBuiltInWideAngleCamera];
    if (systemAtLeast(14, 0)) {
        [types addObject:AVCaptureDeviceTypeExternal];
        // (A phone as a webcam, which the system lists only for an app whose Info.plist asks for it.)
        [types addObject:AVCaptureDeviceTypeContinuityCamera];
    } else {
        [types addObject:AVCaptureDeviceTypeExternalUnknown];
    }
#endif
    return [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:types mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionUnspecified].devices;
}

/// The camera opened when none is named: the system's default, or on an iPhone or iPad the front one.
static AVCaptureDevice *defaultDevice(void) {
#if TARGET_OS_IPHONE
    return [AVCaptureDevice defaultDeviceWithDeviceType:AVCaptureDeviceTypeBuiltInWideAngleCamera mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionFront];
#else
    return [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
#endif
}

#if !TARGET_OS_IPHONE
/// Whether the screen is locked. Every app gets black frames from a Mac's cameras while it is, at the camera's usual
/// rate and with no error. 0 where the system does not say, as for a process outside a login session.
int hs_screen_locked(void) {
    @autoreleasepool {
        NSDictionary *session = CFBridgingRelease(CGSessionCopyCurrentDictionary());
        return [session[@"CGSSessionScreenIsLocked"] boolValue];
    }
}
#endif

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
#if TARGET_OS_IPHONE
        return copy(status == AVAuthorizationStatusRestricted
                        ? @"this device does not let apps use the camera (it is restricted, as by Screen Time or a device policy)"
                        : @"the app has not been let use the camera: allow it in Settings > Privacy & Security > Camera");
#else
        return copy(status == AVAuthorizationStatusRestricted
                        ? @"this Mac does not let apps use the camera (it is restricted, as by a device policy)"
                        : @"the app has not been let use the camera: allow it in System Settings > Privacy & Security > Camera. An app started from a terminal is asking for that terminal");
#endif
    }
}

/// Whether the app's bundle says why it uses the camera (NSCameraUsageDescription). Without it,
/// macOS and iOS end the process the moment it asks for the camera.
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
        AVCaptureDevice *first = defaultDevice();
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
#if TARGET_OS_IPHONE
/// Says how far the frames are to be turned for the world to be upright in them. Set once it is observed.
@property(nonatomic, strong) AVCaptureDeviceRotationCoordinator *rotation;
@property(nonatomic, strong) AVCaptureConnection *connection;
/// Where the session is started and stopped and its frames turned, so that no two happen at once: not the main queue,
/// which is the app's drawing, nor the frames' own.
@property(nonatomic, strong) dispatch_queue_t turning;
/// Set on `turning`: the session is stopped, and turned no more.
@property(nonatomic, assign) BOOL stopped;
/// Why iOS took the camera, if it has.
@property(atomic, copy) NSString *taken;
/// How far clockwise the last frame given was turned, in degrees.
@property(atomic, assign) double frameTurn;
#endif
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
#if TARGET_OS_IPHONE
    CMClockRef clock = self.session.synchronizationClock;
#else
    CMClockRef clock = systemAtLeast(12, 3) ? self.session.synchronizationClock : self.session.masterClock;
#endif
    if (clock && clock != host) stamp = CMSyncConvertTime(stamp, clock, host);
    double age = CMTimeGetSeconds(CMTimeSubtract(CMClockGetTime(host), stamp));
    // (A stamp that is no time, or a little ahead of now, counts as now. A late one is said as late as it is, however
    // late: the tracker lets go of frames too old to show the head as it is.)
    int64_t age_ns = isfinite(age) && age > 0 ? (int64_t)(fmin(age, 3600) * 1e9) : 0;
    if (CVPixelBufferLockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) return;
#if TARGET_OS_IPHONE
    // (Before the frame is given, so that the turn read after it is the frame's or a later one's.)
    self.frameTurn = connection.videoRotationAngle;
#endif
    BOOL planar = CVPixelBufferIsPlanar(pixels);
    const uint8_t *luma = planar ? CVPixelBufferGetBaseAddressOfPlane(pixels, 0) : NULL;
    if (luma) {
        self.onFrame(self.ctx, luma, CVPixelBufferGetBytesPerRowOfPlane(pixels, 0), (uint32_t)CVPixelBufferGetWidthOfPlane(pixels, 0), (uint32_t)CVPixelBufferGetHeightOfPlane(pixels, 0), age_ns);
    }
    CVPixelBufferUnlockBaseAddress(pixels, kCVPixelBufferLock_ReadOnly);
    if (!luma) [self ended:@"the camera gave a frame that is not the planar picture asked of it"];
}

#if TARGET_OS_IPHONE
static NSString *const ANGLE = @"videoRotationAngleForHorizonLevelCapture";

/// The coordinator's angle changed, as the device was turned: told of on the main queue.
- (void)observeValueForKeyPath:(__unused NSString *)path ofObject:(id)object change:(__unused NSDictionary *)change context:(__unused void *)context {
    AVCaptureDeviceRotationCoordinator *rotation = object;
    dispatch_async(self.turning, ^{
        if (self.stopped) return;
        // (Read here, so that the last turn told of leaves the frames at the angle there is now.)
        NSString *why = [self turn:rotation];
        if (why) [self ended:why];
    });
}

/// Turns the frames to the coordinator's angle. nil when they are; otherwise why not (the tracker would read a head on
/// its side).
- (NSString *)turn:(AVCaptureDeviceRotationCoordinator *)rotation {
    @try {
        CGFloat angle = rotation.videoRotationAngleForHorizonLevelCapture;
        if (![self.connection isVideoRotationAngleSupported:angle]) return [NSString stringWithFormat:@"the camera's frames could not be turned upright (by %g degrees)", (double)angle];
        if (self.connection.videoRotationAngle != angle) self.connection.videoRotationAngle = angle;
        return nil;
    } @catch (NSException *e) {
        return [NSString stringWithFormat:@"the camera's frames could not be turned upright: %@", e.reason ?: e.name];
    }
}

/// Why iOS took the camera from the app, from its notice.
static NSString *interruption(NSNotification *note) {
    switch ((AVCaptureSessionInterruptionReason)[note.userInfo[AVCaptureSessionInterruptionReasonKey] integerValue]) {
        case AVCaptureSessionInterruptionReasonVideoDeviceNotAvailableInBackground: return @"the app went to the background, where iOS gives no camera";
        case AVCaptureSessionInterruptionReasonVideoDeviceInUseByAnotherClient: return @"another app took the camera";
        case AVCaptureSessionInterruptionReasonVideoDeviceNotAvailableWithMultipleForegroundApps: return @"iOS gives no camera to an app sharing the screen with another";
        case AVCaptureSessionInterruptionReasonVideoDeviceNotAvailableDueToSystemPressure: return @"iOS turned the camera off, as the device is too hot or short of power";
        default: return [NSString stringWithFormat:@"iOS took the camera from the app (reason %@)", note.userInfo[AVCaptureSessionInterruptionReasonKey]];
    }
}
#endif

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
            AVCaptureDevice *device = id ? [AVCaptureDevice deviceWithUniqueID:@(id)] : defaultDevice();
            if (!device) {
#if TARGET_OS_IPHONE
                NSString *none = @"this device has no front camera";
#else
                NSString *none = @"this Mac has no camera";
#endif
                *error = copy(id ? [NSString stringWithFormat:@"camera %s is not among the cameras there are now", id] : none);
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
            __weak HSCamera *weak = camera;
            NSNotificationCenter *centre = NSNotificationCenter.defaultCenter;
            camera.observers = [NSMutableArray array];
            void (^watch)(void) = ^{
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
            };
#if TARGET_OS_IPHONE
            // (Before the session starts, so that a camera taken as it starts is told of.)
            watch();
            [camera.observers addObject:[centre addObserverForName:AVCaptureSessionWasInterruptedNotification
                                                            object:session
                                                             queue:nil
                                                        usingBlock:^(NSNotification *note) {
                                                            NSString *why = interruption(note);
                                                            weak.taken = why;
                                                            [weak ended:why];
                                                        }]];
            // Center Stage moves the picture after the player, and the tracker would read the head as keeping still.
            AVCaptureDevice.centerStageControlMode = AVCaptureCenterStageControlModeApp;
            AVCaptureDevice.centerStageEnabled = NO;
#endif
            // The camera is held while the session starts, so that the session does not change its format.
            if (![device lockForConfiguration:&error]) return copy([NSString stringWithFormat:@"the camera %@ could not be set up: %@", device.localizedName, error.localizedDescription]);
            @try {
                device.activeFormat = camera.formats[i];
                device.activeVideoMinFrameDuration = camera.ranges[i].minFrameDuration;
                device.activeVideoMaxFrameDuration = camera.ranges[i].minFrameDuration;
#if TARGET_OS_IPHONE
                // (Once the format is set. Observed first and read after, so that no turn falls between.)
                camera.connection = connection;
                camera.turning = dispatch_queue_create("headshot.camera.turning", dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0));
                AVCaptureDeviceRotationCoordinator *rotation = [[AVCaptureDeviceRotationCoordinator alloc] initWithDevice:device previewLayer:nil];
                [rotation addObserver:camera forKeyPath:ANGLE options:0 context:NULL];
                camera.rotation = rotation;
                __block NSString *failed = nil;
                dispatch_sync(camera.turning, ^{
                    failed = [camera turn:rotation];
                    if (failed) return;
                    @try {
                        [session startRunning];
                    } @catch (NSException *e) {
                        failed = [NSString stringWithFormat:@"the camera %@ did not start: %@", device.localizedName, e.reason ?: e.name];
                    }
                });
                if (failed) return copy(failed);
#else
                [session startRunning];
#endif
            } @finally {
                [device unlockForConfiguration];
            }
#if TARGET_OS_IPHONE
            if (!session.running && camera.taken) return copy([NSString stringWithFormat:@"the camera %@ did not start: %@", device.localizedName, camera.taken]);
#endif
            if (!session.running) return copy([NSString stringWithFormat:@"the camera %@ did not start", device.localizedName]);
#if !TARGET_OS_IPHONE
            watch();
#endif
            return NULL;
        } @catch (NSException *e) {
            return copy([NSString stringWithFormat:@"the camera %@ did not start: %@", device.localizedName, e.reason ?: e.name]);
        }
    }
}

#if TARGET_OS_IPHONE
/// How far clockwise the camera's frames are turned upright, in degrees: the last frame given's turn.
double hs_turn(void *handle) {
    return ((__bridge HSCamera *)handle).frameTurn;
}

/// 1 for a camera on the screen's side of the device.
int hs_front(void *handle) {
    return ((__bridge HSCamera *)handle).device.position == AVCaptureDevicePositionFront;
}
#endif

/// Stops the camera and lets it go. No callback is made once this returns.
void hs_close(void *handle) {
    @autoreleasepool {
        HSCamera *camera = (__bridge_transfer HSCamera *)handle;
        for (id observer in camera.observers) [NSNotificationCenter.defaultCenter removeObserver:observer];
#if TARGET_OS_IPHONE
        // (On the main queue, where turns are told of, so that none is being told of as its observer goes; the block
        // holds the camera until then.)
        AVCaptureDeviceRotationCoordinator *rotation = camera.rotation;
        if (rotation) {
            dispatch_async(dispatch_get_main_queue(), ^{
                [rotation removeObserver:camera forKeyPath:ANGLE];
            });
        }
#endif
        if (camera.queue) {
            dispatch_sync(camera.queue, ^{
                camera.closed = YES;
            });
        }
        void (^stop)(void) = ^{
            @try {
                [camera.output setSampleBufferDelegate:nil queue:NULL];
                [camera.session stopRunning];
            } @catch (NSException *e) {
                // (It is being let go either way.)
            }
        };
#if TARGET_OS_IPHONE
        // (With no queue to turn on, the session was never started.)
        if (camera.turning) {
            dispatch_sync(camera.turning, ^{
                camera.stopped = YES;
                stop();
            });
        }
#else
        stop();
#endif
    }
}

#pragma clang diagnostic pop
