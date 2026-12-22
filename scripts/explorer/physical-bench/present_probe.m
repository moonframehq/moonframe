// Lightweight Metal drawable presentation probe for physical-Mac benchmarks.
// Leaves framebufferOnly untouched and performs zero texture blits or readbacks.
// Logs acquire, commit, GPU complete, and MTLDrawable.presentedTime to MF_PRESENT_LOG.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>
#include <fcntl.h>
#include <mach/mach_time.h>
#include <math.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <unistd.h>

typedef id<MTLCommandBuffer> Buffer;
typedef id<CAMetalDrawable> Drawable;
typedef unsigned long long Stamp;

static Drawable (*orig_next)(CAMetalLayer *, SEL);
static void (*orig_present_drawable)(Buffer, SEL, Drawable);
static void (*orig_commit)(Buffer, SEL);
static id<MTLRenderCommandEncoder> (*orig_render_encoder)(Buffer, SEL, MTLRenderPassDescriptor *);
static void (*orig_drawable_present)(Drawable, SEL);

static char kSeqKey, kBufSeqKey, kLayerIdKey;
static atomic_uint g_seq, g_layer_seq;
static mach_timebase_info_data_t g_base;
static int g_fd = -1;

static Stamp to_ns(double seconds) {
    if (!(seconds > 0.0)) return 0;
    return (Stamp)llround(seconds * 1e9);
}

static Stamp mono_ns(void) {
    return (Stamp)(((__uint128_t)mach_absolute_time() * g_base.numer) / g_base.denom);
}

static void emit(const char *kind, unsigned seq, Stamp t_ns, Stamp a, Stamp b) {
    if (g_fd < 0) return;
    char buf[192];
    int n = snprintf(buf, sizeof(buf), "%s %u %llu %llu %llu\n", kind, seq, t_ns, a, b);
    if (n > 0 && n < (int)sizeof(buf)) {
        ssize_t _ignored = write(g_fd, buf, (size_t)n);
        (void)_ignored;
    }
}

static void emit_calibrate(void) {
    Stamp lo = mono_ns();
    Stamp media = to_ns(CACurrentMediaTime());
    Stamp hi = mono_ns();
    emit("calibrate", 0, lo, media, hi);

    Stamp wlo = mono_ns();
    struct timeval tv;
    gettimeofday(&tv, NULL);
    Stamp wall_us = (Stamp)tv.tv_sec * 1000000ULL + (Stamp)tv.tv_usec;
    Stamp whi = mono_ns();
    emit("wall", 0, wlo, wall_us, whi);
}

static void attach_seq(Buffer command, NSNumber *num) {
    if (!num) return;
    objc_setAssociatedObject(command, &kBufSeqKey, num, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

static id<MTLRenderCommandEncoder> hook_render_encoder(
    Buffer command, SEL sel, MTLRenderPassDescriptor *pass
) {
    NSNumber *seq = objc_getAssociatedObject(pass.colorAttachments[0].texture, &kSeqKey);
    if (!seq) seq = objc_getAssociatedObject(pass.colorAttachments[0].resolveTexture, &kSeqKey);
    attach_seq(command, seq);
    return orig_render_encoder(command, sel, pass);
}

static void hook_present_drawable(Buffer command, SEL sel, Drawable d) {
    NSNumber *num = objc_getAssociatedObject(d, &kSeqKey);
    if (num) {
        attach_seq(command, num);
        emit("present_req", num.unsignedIntValue, mono_ns(), d.drawableID, 0);
    }
    orig_present_drawable(command, sel, d);
}

static void hook_drawable_present(Drawable d, SEL sel) {
    NSNumber *num = objc_getAssociatedObject(d, &kSeqKey);
    if (num) {
        emit("direct_present", num.unsignedIntValue, mono_ns(), d.drawableID, 0);
    }
    orig_drawable_present(d, sel);
}

static void hook_commit(Buffer command, SEL sel) {
    NSNumber *num = objc_getAssociatedObject(command, &kBufSeqKey);
    if (!num) {
        orig_commit(command, sel);
        return;
    }
    unsigned seq = num.unsignedIntValue;
    objc_setAssociatedObject(command, &kBufSeqKey, nil, OBJC_ASSOCIATION_ASSIGN);
    [command addCompletedHandler:^(Buffer done) {
        emit("complete", seq, mono_ns(), (Stamp)done.status, to_ns(done.GPUEndTime));
    }];
    Stamp before = mono_ns();
    orig_commit(command, sel);
    emit("commit", seq, before, mono_ns(), 0);
}

static IMP swizzle(Class cls, SEL sel, IMP imp) {
    Method m = class_getInstanceMethod(cls, sel);
    if (!m) return NULL;
    return method_setImplementation(m, imp);
}

static void register_drawable(Drawable d) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        id<MTLDevice> dev = d.layer.device;
        id<MTLCommandQueue> q = [dev newCommandQueue];
        Class cb_cls = object_getClass([q commandBuffer]);
        Class dr_cls = object_getClass(d);
        orig_render_encoder = (void *)swizzle(
            cb_cls, @selector(renderCommandEncoderWithDescriptor:), (IMP)hook_render_encoder
        );
        orig_present_drawable = (void *)swizzle(
            cb_cls, @selector(presentDrawable:), (IMP)hook_present_drawable
        );
        orig_commit = (void *)swizzle(cb_cls, @selector(commit), (IMP)hook_commit);
        orig_drawable_present = (void *)swizzle(
            dr_cls, @selector(present), (IMP)hook_drawable_present
        );
    });
    unsigned seq = atomic_fetch_add(&g_seq, 1) + 1;
    NSNumber *num = @(seq);
    objc_setAssociatedObject(d, &kSeqKey, num, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    if (d.texture) {
        objc_setAssociatedObject(d.texture, &kSeqKey, num, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    unsigned lid_val = 0;
    CAMetalLayer *layer = d.layer;
    if (layer) {
        NSNumber *lid = objc_getAssociatedObject(layer, &kLayerIdKey);
        if (!lid) {
            lid_val = atomic_fetch_add(&g_layer_seq, 1) + 1;
            objc_setAssociatedObject(layer, &kLayerIdKey, @(lid_val), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        } else {
            lid_val = lid.unsignedIntValue;
        }
    }
    emit("acquire", seq, mono_ns(), d.drawableID, lid_val);
    [d addPresentedHandler:^(id<MTLDrawable> shown) {
        Stamp at = mono_ns();
        emit("presented", seq, at, shown.drawableID, to_ns(shown.presentedTime));
    }];
}

static Drawable hook_next(CAMetalLayer *layer, SEL sel) {
    Drawable d = orig_next(layer, sel);
    if (d) {
        register_drawable(d);
    } else {
        emit("empty", 0, mono_ns(), 0, 0);
    }
    return d;
}

__attribute__((constructor)) static void init_probe(void) {
    const char *path = getenv("MF_PRESENT_LOG");
    if (!path || !path[0]) return;
    // Do not propagate to child processes (e.g. shells/providers).
    unsetenv("MF_PRESENT_LOG");
    unsetenv("DYLD_INSERT_LIBRARIES");
    if (mach_timebase_info(&g_base) != KERN_SUCCESS) return;
    g_fd = open(path, O_CREAT | O_WRONLY | O_TRUNC | O_CLOEXEC, 0644);
    if (g_fd < 0) return;
    emit("start", 0, mono_ns(), g_base.numer, g_base.denom);
    emit_calibrate();
    orig_next = (void *)swizzle([CAMetalLayer class], @selector(nextDrawable), (IMP)hook_next);
}
