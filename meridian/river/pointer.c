// Smoke driver. Keep one virtual device alive across frame captures.
#include <stdio.h>
#include <string.h>
#include <time.h>
#include "pointer.h"

static struct zwlr_virtual_pointer_v1 *pointer;

static void global(void *data, struct wl_registry *registry, uint32_t id,
                   const char *name, uint32_t version) {
    const struct wl_interface *iface = &zwlr_virtual_pointer_manager_v1_interface;
    if (strcmp(name, iface->name) == 0) {
        struct zwlr_virtual_pointer_manager_v1 *manager =
            wl_registry_bind(registry, id, iface, 1);
        pointer = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, NULL);
        zwlr_virtual_pointer_manager_v1_destroy(manager);
    }
}

static void removed(void *data, struct wl_registry *registry, uint32_t id) {}

int main(void) {
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) return 1;
    const struct wl_registry_listener listener = {global, removed};
    wl_registry_add_listener(wl_display_get_registry(display), &listener, NULL);
    if (wl_display_roundtrip(display) < 0 || !pointer) return 1;
    unsigned x, y, button, state;
    while (scanf("%u %u %u %u", &x, &y, &button, &state) == 4) {
        struct timespec now;
        clock_gettime(CLOCK_MONOTONIC, &now);
        uint32_t ms = now.tv_sec * 1000 + now.tv_nsec / 1000000;
        if (button)
            zwlr_virtual_pointer_v1_button(pointer, ms, button, state);
        else
            zwlr_virtual_pointer_v1_motion_absolute(pointer, ms, x, y, 1280, 720);
        zwlr_virtual_pointer_v1_frame(pointer);
        if (wl_display_roundtrip(display) < 0) return 1;
    }
    zwlr_virtual_pointer_v1_destroy(pointer);
    wl_display_disconnect(display);
    return 0;
}
