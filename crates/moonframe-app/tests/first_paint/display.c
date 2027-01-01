// Read the Xvfb root framebuffer only when it changes. The observer never
// sends input. Its X connection is used from one Python thread at a time.
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/extensions/Xdamage.h>
#include <err.h>
#include <poll.h>
#include <stdint.h>
#include <string.h>
#include <time.h>

static Display *d;
static Window root;
static Damage damage;
static int damage_base, width, height;

int open_display(const char *name,int w,int h){
    int error;
    d=XOpenDisplay(name);
    if (!d || !XDamageQueryExtension(d,&damage_base,&error)) return 0;
    root=DefaultRootWindow(d);
    width=w;
    height=h;
    damage=XDamageCreate(d,root,XDamageReportNonEmpty);
    XSync(d,False);
    return 1;
}

static uint64_t nanos(void){
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC,&ts);
    return ts.tv_sec*1000000000ULL+ts.tv_nsec;
}

int next_frame(char *dst, uint64_t *times){
    struct pollfd fd={.fd=ConnectionNumber(d),.events=POLLIN};
    if(!XPending(d) && poll(&fd,1,100)<=0) return 0;
    int found=0;
    while(XPending(d)){
        XEvent event;
        XNextEvent(d,&event);
        if(event.type==damage_base+XDamageNotify) found=1;
    }
    if(!found) return 0;
    XDamageSubtract(d,damage,None,None);
    times[0]=nanos();
    XImage *im=XGetImage(d,root,0,0,width,height,AllPlanes,ZPixmap);
    times[1]=nanos();
    if(!im || im->bits_per_pixel!=32 || im->bytes_per_line!=width*4 || im->red_mask!=0xff0000)
        errx(2,"expected little endian Xvfb -screen 0 WxHx24");
    memcpy(dst,im->data,(size_t)width*height*4);
    XDestroyImage(im);
    return 1;
}
void close_display(void){
    XDamageDestroy(d,damage);
    XCloseDisplay(d);
}
