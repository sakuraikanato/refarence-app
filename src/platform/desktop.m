#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

typedef struct {
    uint64_t display;
    float origin[2], size[2], workMin[2], workMax[2], scale;
} Screen;

// Convert AppKit's bottom-left coordinates to the top-left origin used by winit.
size_t rv_screens(Screen *out, size_t capacity) {
    @autoreleasepool {
        NSArray<NSScreen *> *screens = NSScreen.screens;
        CGFloat top = NSMaxY(screens.firstObject.frame);
        size_t n = 0;
        for (NSScreen *s in screens) {
            if (n == capacity) break;
            NSRect f = s.frame, v = s.visibleFrame;
            out[n++] = (Screen){
                [s.deviceDescription[@"NSScreenNumber"] unsignedLongLongValue],
                {NSMinX(f), top - NSMaxY(f)}, {NSWidth(f), NSHeight(f)},
                {NSMinX(v)-NSMinX(f), NSMaxY(f)-NSMaxY(v)},
                {NSMaxX(v)-NSMinX(f), NSMaxY(f)-NSMinY(v)}, 1
            };
        }
        return n;
    }
}

bool rv_dragging(void) { return (NSEvent.pressedMouseButtons & 1) != 0; }

// Retain the accessibility element itself. Window titles and array indices can change.
bool rv_allowed(void) { return AXIsProcessTrusted(); }
void rv_retain(const void *key) { CFRetain(key); }
void rv_release(const void *key) { CFRelease(key); }
bool rv_equal(const void *a, const void *b) { return CFEqual(a,b); }

static id attribute(AXUIElementRef item, CFStringRef name) {
    CFTypeRef value = NULL;
    AXUIElementCopyAttributeValue(item, name, &value);
    return CFBridgingRelease(value);
}

typedef void (*WindowCallback)(void *, const void *, const char *, const char *, const uint8_t *);
void rv_windows(void *context, WindowCallback add) {
    @autoreleasepool {
        for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
            if (app.processIdentifier == getpid() || app.activationPolicy != NSApplicationActivationPolicyRegular) continue;
            AXUIElementRef owner = AXUIElementCreateApplication(app.processIdentifier);
            AXUIElementSetMessagingTimeout(owner,0.12);
            NSArray *items = attribute(owner,kAXWindowsAttribute);
            CFRelease(owner);
            if (!items.count) continue;
            NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                pixelsWide:32 pixelsHigh:32 bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES
                isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:128 bitsPerPixel:32];
            [NSGraphicsContext saveGraphicsState];
            NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
            [app.icon drawInRect:NSMakeRect(0,0,32,32) fromRect:NSZeroRect operation:NSCompositingOperationCopy fraction:1];
            [NSGraphicsContext restoreGraphicsState];
            for (id value in items) {
                AXUIElementRef window = (__bridge AXUIElementRef)value;
                AXUIElementSetMessagingTimeout(window,0.06);
                if (![attribute(window,kAXSubroleAttribute) isEqualToString:@"AXStandardWindow"]) continue;
                NSString *title = attribute(window,kAXTitleAttribute);
                add(context, window, (app.localizedName ?: @"アプリ").UTF8String,
                    (title.length ? title : @"名称未設定").UTF8String, bitmap.bitmapData);
            }
        }
    }
}

// 0 closed, 1 minimized, 2 inactive (including dialogs), 3 foreground.
int rv_state(AXUIElementRef window) {
    @autoreleasepool {
        pid_t pid = 0;
        if (AXUIElementGetPid(window,&pid) != kAXErrorSuccess) return 0;
        CFTypeRef value = NULL;
        AXError status = AXUIElementCopyAttributeValue(window,kAXMinimizedAttribute,&value);
        if (status == kAXErrorInvalidUIElement || ![NSRunningApplication runningApplicationWithProcessIdentifier:pid]) return 0;
        if ([CFBridgingRelease(value) boolValue]) return 1;
        if (NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier != pid) return 2;
        AXUIElementRef owner = AXUIElementCreateApplication(pid);
        AXUIElementSetMessagingTimeout(owner,0.05);
        id front = attribute(owner,kAXFocusedWindowAttribute);
        CFRelease(owner);
        if (!front || !CFEqual(window,(__bridge CFTypeRef)front)) return 2;
        if ([attribute(window,CFSTR("AXSheets")) count] > 0) return 2;
        return 3;
    }
}

void rv_raise_group(void) {
    if (!NSApp.isActive || !NSApp.keyWindow || NSApp.modalWindow) return;
    NSWindow *key = NSApp.keyWindow;
    for (NSWindow *w in NSApp.orderedWindows.reverseObjectEnumerator) {
        if (w != key && w.isVisible && !w.isMiniaturized && w.isOnActiveSpace && w.canBecomeMainWindow)
            [w orderWindow:NSWindowBelow relativeTo:key.windowNumber];
    }
}

#import <ImageIO/ImageIO.h>
// ImageIO reads only the in-memory bytes. Let Core Graphics convert embedded color to sRGB.
bool rv_decode(const uint8_t *bytes, size_t count, uint32_t *w, uint32_t *h, uint8_t *out) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytesNoCopy:(void *)bytes length:count freeWhenDone:NO];
        CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
        if (!src) return false;
        NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
        uint32_t width=[props[(__bridge id)kCGImagePropertyPixelWidth] unsignedIntValue];
        uint32_t height=[props[(__bridge id)kCGImagePropertyPixelHeight] unsignedIntValue];
        int orientation=[props[(__bridge id)kCGImagePropertyOrientation] intValue];
        if (orientation >= 5 && orientation <= 8) {uint32_t t=width;width=height;height=t;}
        if (!out) {
            *w=width; *h=height; CFRelease(src); return width && height;
        }
        if (width != *w || height != *h) {CFRelease(src); return false;}
        NSDictionary *opts=@{(__bridge id)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
                             (__bridge id)kCGImageSourceCreateThumbnailWithTransform:@YES,
                             (__bridge id)kCGImageSourceThumbnailMaxPixelSize:@(MAX(width,height))};
        CGImageRef image=CGImageSourceCreateThumbnailAtIndex(src,0,(__bridge CFDictionaryRef)opts);
        CFRelease(src);
        if (!image) return false;
        CGColorSpaceRef srgb=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx=CGBitmapContextCreate(out,width,height,8,width*4,srgb,kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(srgb);
        if (ctx) {
            CGContextDrawImage(ctx,CGRectMake(0,0,width,height),image);
            CGContextRelease(ctx);
        }
        CGImageRelease(image);
        return ctx != NULL;
    }
}
