#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <wayland-client.h>
#include <X11/Xlib.h>
#include "fake-input.h"
static struct org_kde_kwin_fake_input *input;
static void global(void *data, struct wl_registry *registry, uint32_t name, const char *interface, uint32_t version) {
    if (!strcmp(interface,org_kde_kwin_fake_input_interface.name)) {
        input = wl_registry_bind(registry,name,&org_kde_kwin_fake_input_interface,version < 6 ? version : 6);
    }
}
static void removed(void *data, struct wl_registry *registry,uint32_t name) {}
static const struct wl_registry_listener listener = {global,removed};
int main(int argc,char **argv) {
    const char *socket = getenv("WAYLAND_DISPLAY");
    if (!socket || strncmp(socket, "endcord-", 8) || (argc != 2 && argc != 4 && argc != 5)) return 1;
    struct wl_display *d=wl_display_connect(socket);
    if (!d) return 1;
    struct wl_registry *r=wl_display_get_registry(d);
    wl_registry_add_listener(r,&listener,0);
    wl_display_roundtrip(d);
    if (!input) return 2;
    org_kde_kwin_fake_input_authenticate(input,"Endcord Phoenix UI test","Exercise UI on a dedicated virtual output");
    wl_display_roundtrip(d);
    if (argc == 2) {
        org_kde_kwin_fake_input_keyboard_key(input,atoi(argv[1]),1);
        wl_display_roundtrip(d);
        usleep(100000);
        org_kde_kwin_fake_input_keyboard_key(input,atoi(argv[1]),0);
    } else {
        Display *x=XOpenDisplay(0);
        if (!x) return 3;
        int px,py;
        Window child;
        const char *target = getenv("ENDCORD_TEST_WINDOW");
        if (!target) return 4;
        Window window = strtoul(target,0,0);
        if (!XTranslateCoordinates(x,window,DefaultRootWindow(x),atoi(argv[1]),atoi(argv[2]),&px,&py,&child)) return 4;

        org_kde_kwin_fake_input_pointer_motion_absolute(input,wl_fixed_from_int(px),wl_fixed_from_int(py));
        wl_display_roundtrip(d);
        usleep(160000);
        if (argc == 5) {
            for (int step=0; step<atoi(argv[4]); ++step) {
                org_kde_kwin_fake_input_axis(input, 0, wl_fixed_from_int(atoi(argv[3])));
                wl_display_roundtrip(d);
                usleep(12000);
            }
        } else {
            int btn=atoi(argv[3]);
            org_kde_kwin_fake_input_button(input,btn,1);
            wl_display_roundtrip(d);
            usleep(100000);
            org_kde_kwin_fake_input_button(input,btn,0);
        }
    }
    wl_display_roundtrip(d);
    org_kde_kwin_fake_input_destroy(input);
    wl_display_disconnect(d);
}
