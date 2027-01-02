// Runs exclusively on photo workers. No waiting on an AppKit or GPUI thread.
#import <CoreImage/CoreImage.h>
#import <ImageIO/ImageIO.h>
#import <Metal/Metal.h>
#import <Foundation/Foundation.h>

static id<MTLDevice> device;
static id<MTLCommandQueue> queue;
static id<MTLComputePipelineState> graph;
static CIContext *context;

static void prepare(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        device = MTLCreateSystemDefaultDevice();
        queue = [device newCommandQueue];
        context = [CIContext contextWithMTLDevice:device options:@{
            kCIContextCacheIntermediates: @NO, kCIContextWorkingFormat: @(kCIFormatRGBAh)
        }];
    });
}

// Rust owns both buffers. Return the required dimensions before allocating
// pixel storage. A second call must match the dimensions from the first.
bool photo_decode(const uint8_t *bytes, size_t size, bool raw, uint32_t *shape,
                  uint16_t *pixels) {
    @autoreleasepool { @try {
        prepare();
        if (!context) return false;
        NSData *data = [NSData dataWithBytes:bytes length:size];
        CIImage *image;
        if (raw) {
            if (@available(macOS 12.0, *)) {
                CIRAWFilter *decoder = [CIRAWFilter filterWithImageData:data identifierHint:nil];
                decoder.boostAmount = 0;
                decoder.boostShadowAmount = 0;
                decoder.extendedDynamicRangeAmount = 1;
                image = decoder.outputImage;
            } else return false;
        } else {
            image = [CIImage imageWithData:data options:@{kCIImageApplyOrientationProperty:@YES}];
        }
        if (!image) return false;
        CGRect box = CGRectIntegral(image.extent);
        double w = box.size.width, h = box.size.height;
        if (!(w > 0 && h > 0 && w <= 16384 && h <= 16384 && w*h <= 64000000)) return false;
        if (!pixels) {
            shape[0] = w; shape[1] = h;
            return true;
        }
        if (w != shape[0] || h != shape[1]) return false;
        CGColorSpaceRef linear = CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearSRGB);
        if (!linear) return false;
        @try {
            [context render:image toBitmap:pixels rowBytes:shape[0]*8 bounds:box
                     format:kCIFormatRGBAh colorSpace:linear];
        } @finally { CGColorSpaceRelease(linear); }
        return true;
    } @catch (NSException *exception) { return false; } }
}

static id<MTLBuffer> scratch(NSString *key, size_t length) {
    NSMutableDictionary *pool = NSThread.currentThread.threadDictionary;
    id<MTLBuffer> buffer = pool[key];
    if (buffer.length < length) {
        buffer = [device newBufferWithLength:length options:MTLResourceStorageModeShared];
        pool[key] = buffer;
    }
    return buffer;
}

bool photo_gpu(const float *input, float *output, const uint32_t *settings,
               const float *profile, uint32_t count, const uint8_t *text, size_t length) {
    @autoreleasepool { @try {
        prepare();
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            NSError *error = nil;
            NSString *source = [[NSString alloc] initWithBytes:text length:length encoding:NSUTF8StringEncoding];
            id<MTLLibrary> library = [device newLibraryWithSource:source options:nil error:&error];
            id<MTLFunction> kernel = [library newFunctionWithName:@"photo"];
            if (kernel) graph = [device newComputePipelineStateWithFunction:kernel error:&error];
            if (!graph) NSLog(@"Photo compute unavailable: %@",error);
        });
        if (!graph || !queue) return false;
        size_t inLength = (size_t)settings[1]*settings[3]*12, outLength = (size_t)count*12;
        id<MTLBuffer> src = scratch(@"mf.photo.input",inLength);
        id<MTLBuffer> dst = scratch(@"mf.photo.output",outLength);
        id<MTLBuffer> film = scratch(@"mf.photo.film",2137*4);
        if (!src || !dst || !film) return false;
        memcpy(src.contents,input,inLength);
        memcpy(film.contents,profile,2137*4);
        id<MTLCommandBuffer> command = [queue commandBuffer];
        id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
        if (!encoder) return false;
        [encoder setComputePipelineState:graph];
        [encoder setBuffer:src offset:0 atIndex:0];
        [encoder setBuffer:dst offset:0 atIndex:1];
        [encoder setBytes:settings length:17*4 atIndex:2];
        [encoder setBuffer:film offset:0 atIndex:3];
        [encoder dispatchThreads:MTLSizeMake(count,1,1)
            threadsPerThreadgroup:MTLSizeMake(graph.threadExecutionWidth,1,1)];
        [encoder endEncoding];
        [command commit];
        [command waitUntilCompleted];
        if (command.status != MTLCommandBufferStatusCompleted) return false;
        memcpy(output,dst.contents,outLength);
        return true;
    } @catch (NSException *exception) { return false; } }
}
