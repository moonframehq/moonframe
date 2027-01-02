#include <cstring>
#include "process.h"
static_assert(sizeof(Profile)==2137*sizeof(float), "profile layout");
static_assert(sizeof(Settings)==17*sizeof(float), "render arguments");

extern "C" void photo_cpu(const float *source, float *dst, const Settings *s,
                          const float *packed, unsigned count) {
    Profile p;
    std::memcpy(&p,packed,sizeof(p));
    for (unsigned i=0;i<count;++i) develop(source,dst,*s,p,i);
}
