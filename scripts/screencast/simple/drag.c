/* Drags the pointer from one place to another, in points, as a hand would,
 * for the film's sliders: sheprd's own drag is not in every guest's agent.
 *   drag FROM_X FROM_Y TO_X TO_Y [MILLISECONDS]
 *   drag release   lets go of modifier keys a chord sent before left held
 *   cc -O2 -o drag drag.c -framework ApplicationServices */
#include <ApplicationServices/ApplicationServices.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void post(CGEventSourceRef source, CGEventType type, double x, double y) {
    CGEventRef event = CGEventCreateMouseEvent(source, type, CGPointMake(x, y), kCGMouseButtonLeft);
    if (!event) return;
    CGEventSetFlags(event, 0);
    CGEventPost(kCGHIDEventTap, event);
    CFRelease(event);
}

/* Command, Shift, Option, Control (left and right) and fn. */
static int release(void) {
    static const CGKeyCode keys[] = {55, 54, 56, 60, 58, 61, 59, 62, 63};
    CGEventSourceRef source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    for (size_t i = 0; i < sizeof keys / sizeof *keys; i++) {
        CGEventRef up = CGEventCreateKeyboardEvent(source, keys[i], false);
        if (!up) continue;
        CGEventSetFlags(up, 0);
        CGEventPost(kCGHIDEventTap, up);
        CFRelease(up);
    }
    if (source) CFRelease(source);
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 2 && strcmp(argv[1], "release") == 0) return release();
    if (argc < 5) return 2;
    double fx = atof(argv[1]), fy = atof(argv[2]), tx = atof(argv[3]), ty = atof(argv[4]);
    int steps = (argc > 5 ? atoi(argv[5]) : 1200) / 16;
    CGEventSourceRef source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    post(source, kCGEventMouseMoved, fx, fy);
    usleep(150000);
    post(source, kCGEventLeftMouseDown, fx, fy);
    usleep(120000);
    for (int i = 1; i <= steps; i++) {
        double t = (double)i / steps, eased = t * t * (3 - 2 * t);
        post(source, kCGEventLeftMouseDragged, fx + (tx - fx) * eased, fy + (ty - fy) * eased);
        usleep(16000);
    }
    usleep(120000);
    post(source, kCGEventLeftMouseUp, tx, ty);
    if (source) CFRelease(source);
    return 0;
}
