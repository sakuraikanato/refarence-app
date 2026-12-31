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
