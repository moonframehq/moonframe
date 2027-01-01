// Explicit picker actions only. AppKit owns the chooser, an import worker
// waits for the selection, and the worker verifies content before ingestion.
#import <AppKit/AppKit.h>
#import <ImageCaptureCore/ImageCaptureCore.h>
#import <PhotosUI/PhotosUI.h>
#import <Quartz/Quartz.h>

@interface MFPhotoChooser : NSObject <NSWindowDelegate, PHPickerViewControllerDelegate,
    IKDeviceBrowserViewDelegate, IKCameraDeviceViewDelegate>
@property(strong) NSWindow *window;
@property(strong) IKCameraDeviceView *camera;
@property(strong) IKDeviceBrowserView *browser;
@property(strong) NSURL *folder;
@property(strong) dispatch_semaphore_t done;
@property(strong) NSMutableArray<NSURL *> *downloads;
@property BOOL copying;
@property BOOL finished;
@property(strong) NSProgress *load;
- (void)finish;
- (void)loadNext:(NSEnumerator<PHPickerResult *> *)items API_AVAILABLE(macos(13.0));
@property BOOL failed;
@end

@implementation MFPhotoChooser

- (void)showCamera {
    self.browser = [[IKDeviceBrowserView alloc] initWithFrame:NSMakeRect(0,0,210,540)];
    self.browser.displaysNetworkCameras = NO;
    self.browser.displaysLocalCameras = YES;
    self.browser.displaysLocalScanners = NO;
    self.browser.displaysNetworkScanners = NO;
    self.camera = [[IKCameraDeviceView alloc] initWithFrame:NSMakeRect(210,0,710,540)];
    self.camera.transferMode = IKCameraDeviceViewTransferModeFileBased;
    self.camera.displaysDownloadsDirectoryControl = NO;
    self.camera.displaysPostProcessApplicationControl = NO;
    self.camera.downloadsDirectory = self.folder;
    self.camera.delegate = self;
    self.browser.delegate = self;
    [self.window.contentView addSubview:self.browser];
    [self.window.contentView addSubview:self.camera];
    self.window.title = @"Camera — download photos, then close to import";
}

- (void)deviceBrowserView:(IKDeviceBrowserView *)view selectionDidChange:(ICDevice *)device {
    self.camera.cameraDevice = [device isKindOfClass:ICCameraDevice.class] ? (ICCameraDevice *)device : nil;
}

- (void)cameraDeviceView:(IKCameraDeviceView *)view didDownloadFile:(ICCameraFile *)file
                location:(NSURL *)url fileData:(NSData *)data error:(NSError *)error {
    if (self.finished) return;
    if (error || !url) { self.failed = YES; return; }
    [self.downloads addObject:url];
    self.window.title = [NSString stringWithFormat:@"Camera — close to import %lu completed downloads",
                            (unsigned long)self.downloads.count];
}

- (void)showPhotos API_AVAILABLE(macos(13.0)) {
    PHPickerConfiguration *config = [[PHPickerConfiguration alloc] init];
    config.filter = PHPickerFilter.imagesFilter;
    config.selectionLimit = 0;
    config.preferredAssetRepresentationMode = PHPickerConfigurationAssetRepresentationModeCurrent;
    PHPickerViewController *picker = [[PHPickerViewController alloc] initWithConfiguration:config];
    picker.delegate = self;
    self.window.contentViewController = picker;
    self.window.title = @"Import from Photos";
}

- (void)picker:(PHPickerViewController *)picker didFinishPicking:(NSArray<PHPickerResult *> *)results
    API_AVAILABLE(macos(13.0)) {
    if (self.copying || self.finished) return;
    self.copying = YES;
    [self.window orderOut:nil];
    [self loadNext:results.objectEnumerator];
}

// Keep chooser state on the main queue. Copy on the provider callback
// queue, before the temporary URL expires. Late callbacks cannot publish.
- (void)loadNext:(NSEnumerator<PHPickerResult *> *)items API_AVAILABLE(macos(13.0)) {
    if (self.finished) return;
    PHPickerResult *item = items.nextObject;
    if (!item) { [self finish]; return; }
    __weak MFPhotoChooser *weakChooser = self;
    NSURL *folder = self.folder;
    self.load = [item.itemProvider loadFileRepresentationForTypeIdentifier:@"public.image"
        completionHandler:^(NSURL *url, NSError *error) {
            if (!weakChooser || weakChooser.finished) return;
            NSString *name = [NSUUID.UUID.UUIDString stringByAppendingPathExtension:url.pathExtension ?: @"jpg"];
            NSURL *target = [folder URLByAppendingPathComponent:name];
            BOOL ok = !error && url && [NSFileManager.defaultManager copyItemAtURL:url toURL:target error:nil];
            dispatch_async(dispatch_get_main_queue(), ^{
                MFPhotoChooser *chooser = weakChooser;
                if (!chooser || chooser.finished) return;
                chooser.load = nil;
                if (!ok) { chooser.failed = YES; [chooser finish]; return; }
                [chooser.downloads addObject:target];
                [chooser loadNext:items];
            });
        }];
}

- (void)windowWillClose:(NSNotification *)notification {
    self.window.delegate = nil;
    self.window = nil;
    [self finish];
}

- (void)finish {
    if (self.finished) return;
    self.finished = YES;
    [self.load cancel];
    self.load = nil;
    self.window.delegate = nil;
    [self.window close];
    self.camera.delegate = nil;
    self.browser.delegate = nil;
    self.camera.cameraDevice = nil;
    self.window = nil;
    self.browser = nil;
    self.camera = nil;
    dispatch_semaphore_signal(self.done);
}
@end

// Called only from a dedicated import worker. Only completed, selected URLs
// in the private staging directory are promoted to the ready subdirectory.
int photo_pick(const char *directory, bool camera, const void *context, bool (*cancelled)(const void *)) {
    @autoreleasepool {
        if (NSThread.isMainThread) return -1;
        if (@available(macOS 13.0,*)) {
            MFPhotoChooser *chooser = [MFPhotoChooser new];
            chooser.done = dispatch_semaphore_create(0);
            chooser.downloads = [NSMutableArray array];
            chooser.folder = [NSURL fileURLWithPath:[NSString stringWithUTF8String:directory] isDirectory:YES];
            dispatch_async(dispatch_get_main_queue(), ^{
                @try {
                    chooser.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,920,540)
                        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                        backing:NSBackingStoreBuffered defer:NO];
                    chooser.window.releasedWhenClosed = NO;
                    chooser.window.delegate = chooser;
                    if (camera) [chooser showCamera]; else [chooser showPhotos];
                    [chooser.window center];
                    [chooser.window makeKeyAndOrderFront:nil];
                } @catch (NSException *exception) {
                    chooser.failed = YES;
                    [chooser finish];
                }
            });
            // A cancellation is complete only after AppKit has closed the
            // window and detached its delegates. Only this import worker waits.
            BOOL closing = NO;
            while (dispatch_semaphore_wait(chooser.done, dispatch_time(DISPATCH_TIME_NOW, 50 * NSEC_PER_MSEC))) {
                if (closing || !cancelled(context)) continue;
                closing = YES;
                dispatch_async(dispatch_get_main_queue(), ^{ [chooser finish]; });
            }
            if (cancelled(context)) return 0;
            if (chooser.failed) return -1;
            NSURL *ready = [chooser.folder URLByAppendingPathComponent:@"ready" isDirectory:YES];
            NSFileManager *fs = NSFileManager.defaultManager;
            if (![fs createDirectoryAtURL:ready withIntermediateDirectories:NO attributes:nil error:nil]) return -1;
            for (NSURL *url in chooser.downloads) {
                if (cancelled(context)) return 0;
                if (![url.URLByResolvingSymlinksInPath.URLByDeletingLastPathComponent.path
                    isEqualToString:chooser.folder.URLByResolvingSymlinksInPath.path]) return -1;
                NSURL *target = [ready URLByAppendingPathComponent:url.lastPathComponent];
                if (![fs moveItemAtURL:url toURL:target error:nil]) return -1;
            }
            return chooser.downloads.count ? 1 : 0;
        }
        return -1;
    }
}
