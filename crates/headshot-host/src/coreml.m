// SPDX-License-Identifier: MIT
// Copyright (c) 2026 itsloopyo

// The nets on Core ML, for coreml.rs: compiled-on-load ML Programs (tools/coreml_models.py
// writes them) with a fixed batch, read on the Neural Engine. A model has one float input,
// (batch, channels, height, width), and the float outputs it is opened for, each (batch, width):
// the pose net's "input" and "pos_size" (batch, 3) and "quat" (batch, 4), the localizer's "x"
// and "logit_box" (1, 5), the landmark net's "input" and "visibility" (1, 68). On iOS the camera
// tilt net too, whose outputs are planes ("up_field" is (1, 2, height, width)): each is taken as
// (batch, width) with every value of a read in its width, row after row.

#import <CoreML/CoreML.h>
#import <Foundation/Foundation.h>
#include <TargetConditionals.h>

static char *copy(NSString *s) {
    return strdup(s.UTF8String ?: "");
}

void hs_ml_free(char *s) {
    free(s);
}

@interface HSModel : NSObject
@property(nonatomic, strong) MLModel *model;
@property(nonatomic, copy) NSString *input;
@property(nonatomic, copy) NSArray<NSNumber *> *shape;
@property(nonatomic, copy) NSArray<NSString *> *outputs;
/// The model compiled for this run, removed when this goes (Core ML may open it again while it runs).
@property(nonatomic, strong) NSURL *compiled;
@end

@implementation HSModel
- (void)dealloc {
    if (_compiled) [NSFileManager.defaultManager removeItemAtURL:_compiled error:nil];
}
@end

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"

/// Compiles and loads the .mlpackage at `path` (on iOS loads the .mlmodelc there, compiled already: an app there is
/// ended without a word, and would leave a compiled copy behind each time), whose input `input` is float of `shape` (four
/// sizes) and which has each of the `count` outputs named in `outputs`. `units`: 0 the Neural
/// Engine (and the CPU), 1 the GPU (and the CPU), 2 all, 3 the CPU only. NULL with `*error` set
/// when it does not load: on a macOS before 13, which ML Programs need, or when the model is not
/// the one asked for.
void *hs_ml_open(const char *path, const char *input, const uint32_t *shape, const char *const *outputs, uint32_t count, uint32_t units, char **error) {
    @autoreleasepool {
        @try {
#if !TARGET_OS_IPHONE
            // (An iOS that has the camera's rotation coordinator, 17, has ML Programs.)
            if (![NSProcessInfo.processInfo isOperatingSystemAtLeastVersion:(NSOperatingSystemVersion){13, 0, 0}]) {
                *error = copy(@"Core ML's ML Programs need macOS 13 or later");
                return NULL;
            }
#endif
            NSError *e = nil;
#if TARGET_OS_IPHONE
            NSURL *compiled = [NSURL fileURLWithPath:@(path)];
#else
            NSURL *package = [NSURL fileURLWithPath:@(path)];
            // (Compiled to a temporary folder each start, removed at close: a cache of it could
            // outlive the model it was compiled from.)
            NSURL *compiled = [MLModel compileModelAtURL:package error:&e];
            if (!compiled) {
                *error = copy([NSString stringWithFormat:@"%s did not compile: %@", path, e.localizedDescription]);
                return NULL;
            }
#endif
            MLModelConfiguration *config = [MLModelConfiguration new];
            // MLComputeUnitsCPUAndNeuralEngine (3) is macOS 13's, which is checked above, and iOS 16's.
            MLComputeUnits want[] = {(MLComputeUnits)3, MLComputeUnitsCPUAndGPU, MLComputeUnitsAll, MLComputeUnitsCPUOnly};
            config.computeUnits = want[units < 4 ? units : 0];
            MLModel *model = [MLModel modelWithContentsOfURL:compiled configuration:config error:&e];
            if (!model) {
#if !TARGET_OS_IPHONE
                [NSFileManager.defaultManager removeItemAtURL:compiled error:nil];
#endif
                *error = copy([NSString stringWithFormat:@"%s did not load: %@", path, e.localizedDescription]);
                return NULL;
            }
            HSModel *h = [HSModel new];
            // (From here a model refused is let go at the return, and its compiled folder with it.)
            h.model = model;
#if !TARGET_OS_IPHONE
            h.compiled = compiled;
#endif
            h.input = @(input);
            h.shape = @[ @(shape[0]), @(shape[1]), @(shape[2]), @(shape[3]) ];
            MLFeatureDescription *in = model.modelDescription.inputDescriptionsByName[h.input];
            NSArray<NSNumber *> *has = in.multiArrayConstraint.shape;
            if (in.type != MLFeatureTypeMultiArray || in.multiArrayConstraint.dataType != MLMultiArrayDataTypeFloat32 || ![has isEqualToArray:h.shape]) {
                *error = copy([NSString stringWithFormat:@"%s takes %@ %@ %@, not float %@", path, h.input, in.multiArrayConstraint ? @(in.multiArrayConstraint.dataType) : @"no array", has, h.shape]);
                return NULL;
            }
            NSMutableArray<NSString *> *names = [NSMutableArray array];
            for (uint32_t k = 0; k < count; k++) {
                NSString *name = @(outputs[k]);
                if (model.modelDescription.outputDescriptionsByName[name].type != MLFeatureTypeMultiArray) {
                    *error = copy([NSString stringWithFormat:@"%s has no output %@", path, name]);
                    return NULL;
                }
                [names addObject:name];
            }
            h.outputs = names;
            return (__bridge_retained void *)h;
        } @catch (NSException *ex) {
            *error = copy([NSString stringWithFormat:@"%s did not load: %@", path, ex.reason ?: ex.name]);
            return NULL;
        }
    }
}

/// Copies output `name`, `batch` reads of `width` values each in whatever shape, into `out` as floats, row after row.
/// NO when it is not that many, or not floats.
static BOOL take(id<MLFeatureProvider> result, NSString *name, NSInteger batch, NSInteger width, float *out) {
    MLMultiArray *a = [result featureValueForName:name].multiArrayValue;
    NSInteger dims = (NSInteger)a.shape.count;
    if (!a || dims < 2 || dims > 4 || a.shape[0].integerValue != batch || a.count != batch * width) return NO;
    // (As four dimensions, the missing ones after the batch of one value each.)
    NSInteger n[4] = {batch, 1, 1, 1}, s[4] = {a.strides[0].integerValue, 0, 0, 0};
    for (NSInteger d = 1; d < dims; d++) {
        n[4 - dims + d] = a.shape[(NSUInteger)d].integerValue;
        s[4 - dims + d] = a.strides[(NSUInteger)d].integerValue;
    }
    NSInteger n1 = n[1], n2 = n[2], n3 = n[3], s0 = s[0], s1 = s[1], s2 = s[2], s3 = s[3];
    MLMultiArrayDataType type = a.dataType;
    __block BOOL ok = YES;
    [a getBytesWithHandler:^(const void *bytes, __unused NSInteger size) {
        float *to = out;
        for (NSInteger i = 0; i < batch; i++) {
            for (NSInteger j = 0; j < n1; j++) {
                for (NSInteger k = 0; k < n2; k++) {
                    for (NSInteger l = 0; l < n3; l++) {
                        NSInteger at = i * s0 + j * s1 + k * s2 + l * s3;
                        switch (type) {
                            case MLMultiArrayDataTypeFloat32: *to++ = ((const float *)bytes)[at]; break;
                            case MLMultiArrayDataTypeFloat16: *to++ = (float)((const __fp16 *)bytes)[at]; break;
                            case MLMultiArrayDataTypeDouble: *to++ = (float)((const double *)bytes)[at]; break;
                            default: ok = NO; return;
                        }
                    }
                }
            }
        }
    }];
    return ok;
}

/// Reads the model's batch from `input` (the product of its shape's floats), writing each
/// output opened for, (batch, `widths[k]`), to `outputs[k]`. NULL when it read; otherwise why not.
char *hs_ml_run(void *handle, float *input, float *const *outputs, const uint32_t *widths) {
    @autoreleasepool {
        HSModel *h = (__bridge HSModel *)handle;
        @try {
            NSError *e = nil;
            NSInteger c = h.shape[1].integerValue, y = h.shape[2].integerValue, x = h.shape[3].integerValue;
            NSArray<NSNumber *> *strides = @[ @(c * y * x), @(y * x), @(x), @1 ];
            // (The caller's buffer, not copied: it outlives the call.)
            MLMultiArray *array = [[MLMultiArray alloc] initWithDataPointer:input shape:h.shape dataType:MLMultiArrayDataTypeFloat32 strides:strides deallocator:nil error:&e];
            if (!array) return copy([NSString stringWithFormat:@"the input array: %@", e.localizedDescription]);
            MLDictionaryFeatureProvider *features = [[MLDictionaryFeatureProvider alloc] initWithDictionary:@{h.input : array} error:&e];
            if (!features) return copy([NSString stringWithFormat:@"the input: %@", e.localizedDescription]);
            id<MLFeatureProvider> result = [h.model predictionFromFeatures:features error:&e];
            if (!result) return copy([NSString stringWithFormat:@"Core ML's read: %@", e.localizedDescription]);
            NSInteger batch = h.shape[0].integerValue;
            for (NSUInteger k = 0; k < h.outputs.count; k++) {
                if (!take(result, h.outputs[k], batch, widths[k], outputs[k])) return copy([NSString stringWithFormat:@"Core ML's read gave %@ of another shape or type", h.outputs[k]]);
            }
            return NULL;
        } @catch (NSException *ex) {
            return copy([NSString stringWithFormat:@"Core ML's read: %@", ex.reason ?: ex.name]);
        }
    }
}

void hs_ml_close(void *handle) {
    @autoreleasepool {
        HSModel *h = (__bridge_transfer HSModel *)handle;
        // (Its compiled folder goes with it, in its dealloc.)
        h.model = nil;
    }
}

#pragma clang diagnostic pop
