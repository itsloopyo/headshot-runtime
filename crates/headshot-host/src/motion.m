// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Core Motion's device motion on an iPhone or iPad, for gravity.rs: started, its newest reading of
// gravity taken as the frames come, and stopped. No handler and no queue: Core Motion keeps the
// newest reading, which is read from the session's thread.

#import <CoreMotion/CoreMotion.h>
#import <Foundation/Foundation.h>

void hs_motion_free(char *s) {
    free(s);
}

/// Starts device motion, a reading each `interval` seconds. NULL with why in *error (strdup's) when the device has none.
void *hs_motion_start(double interval, char **error) {
    @autoreleasepool {
        CMMotionManager *motion = [CMMotionManager new];
        if (!motion.deviceMotionAvailable) {
            *error = strdup("this device gives no device motion (Core Motion), so its gravity is not known");
            return NULL;
        }
        motion.deviceMotionUpdateInterval = interval;
        [motion startDeviceMotionUpdates];
        return (__bridge_retained void *)motion;
    }
}

/// The newest reading: gravity in g on the device's axes into gravity[0..3] and its time, in seconds since the device
/// started, into *at. 0 before the first.
int hs_motion_gravity(void *handle, double *gravity, double *at) {
    @autoreleasepool {
        CMDeviceMotion *reading = ((__bridge CMMotionManager *)handle).deviceMotion;
        if (!reading) return 0;
        CMAcceleration g = reading.gravity;
        gravity[0] = g.x;
        gravity[1] = g.y;
        gravity[2] = g.z;
        *at = reading.timestamp;
        return 1;
    }
}

void hs_motion_stop(void *handle) {
    @autoreleasepool {
        CMMotionManager *motion = (__bridge_transfer CMMotionManager *)handle;
        [motion stopDeviceMotionUpdates];
    }
}
