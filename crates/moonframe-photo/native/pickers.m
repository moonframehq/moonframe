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
    if (self.copying) return;
    self.copying = YES;
    [self.window orderOut:nil];
    // Load one file at a time. The temporary URL expires when its callback returns.
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        for (PHPickerResult *item in results) {
            dispatch_semaphore_t ready = dispatch_semaphore_create(0);
            [item.itemProvider loadFileRepresentationForTypeIdentifier:@"public.image"
                completionHandler:^(NSURL *url, NSError *error) {
                    NSString *name = [NSUUID.UUID.UUIDString stringByAppendingPathExtension:url.pathExtension ?: @"jpg"];
                    NSURL *target = [self.folder URLByAppendingPathComponent:name];
                    if (error || !url || ![NSFileManager.defaultManager copyItemAtURL:url toURL:target error:nil])
                        self.failed = YES;
                    else [self.downloads addObject:target];
                    dispatch_semaphore_signal(ready);
                }];
            dispatch_semaphore_wait(ready, DISPATCH_TIME_FOREVER);
        }
        dispatch_async(dispatch_get_main_queue(), ^{ [self.window close]; });
    });
}

- (void)windowWillClose:(NSNotification *)notification {
    self.camera.delegate = nil;
    self.browser.delegate = nil;
    self.camera.cameraDevice = nil;
    self.window.delegate = nil;
    self.window = nil;
    self.browser = nil;
    self.camera = nil;
    dispatch_semaphore_signal(self.done);
}
@end

// Called only from a dedicated import worker. Only completed, selected URLs
// in the private staging directory are promoted to the ready subdirectory.
int photo_pick(const char *directory, bool camera) {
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
                    dispatch_semaphore_signal(chooser.done);
                }
            });
            dispatch_semaphore_wait(chooser.done, DISPATCH_TIME_FOREVER);
            if (chooser.failed) return -1;
            NSURL *ready = [chooser.folder URLByAppendingPathComponent:@"ready" isDirectory:YES];
            NSFileManager *fs = NSFileManager.defaultManager;
            if (![fs createDirectoryAtURL:ready withIntermediateDirectories:NO attributes:nil error:nil]) return -1;
            for (NSURL *url in chooser.downloads) {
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
