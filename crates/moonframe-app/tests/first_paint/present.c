// Test-only explicit Vulkan layer for one Xvfb process and one software GPU.
// A timestamp records a present attempt, independently of screen damage.
#define VK_NO_PROTOTYPES
#include <vulkan/vk_layer.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static PFN_vkGetInstanceProcAddr next_instance;
static PFN_vkGetDeviceProcAddr next_device;
static PFN_vkQueuePresentKHR next_present;
static VkInstance instance;
static int log_fd = -1;

static VKAPI_ATTR VkResult VKAPI_CALL instance_create(
    const VkInstanceCreateInfo *info, const VkAllocationCallbacks *allocator, VkInstance *out) {
    VkLayerInstanceCreateInfo *chain = (void *)info->pNext;
    while (chain && !(chain->sType == VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO &&
                     chain->function == VK_LAYER_LINK_INFO)) chain = (void *)chain->pNext;
    if (!chain) return VK_ERROR_INITIALIZATION_FAILED;
    next_instance = chain->u.pLayerInfo->pfnNextGetInstanceProcAddr;
    chain->u.pLayerInfo = chain->u.pLayerInfo->pNext;
    PFN_vkCreateInstance create = (PFN_vkCreateInstance)next_instance(NULL,"vkCreateInstance");
    VkResult result = create(info,allocator,out);
    if (result==VK_SUCCESS) instance = *out;
    return result;
}

static VKAPI_ATTR VkResult VKAPI_CALL device_create(VkPhysicalDevice phys,
    const VkDeviceCreateInfo *info, const VkAllocationCallbacks *allocator, VkDevice *out) {
    VkLayerDeviceCreateInfo *chain = (void *)info->pNext;
    while (chain && !(chain->sType == VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO &&
                     chain->function == VK_LAYER_LINK_INFO)) chain = (void *)chain->pNext;
    if (!chain) return VK_ERROR_INITIALIZATION_FAILED;
    PFN_vkCreateDevice create = (PFN_vkCreateDevice)
        chain->u.pLayerInfo->pfnNextGetInstanceProcAddr(instance,"vkCreateDevice");
    next_device = chain->u.pLayerInfo->pfnNextGetDeviceProcAddr;
    chain->u.pLayerInfo = chain->u.pLayerInfo->pNext;
    VkResult result = create(phys,info,allocator,out);
    if (result == VK_SUCCESS) {
        next_present = (PFN_vkQueuePresentKHR)next_device(*out,"vkQueuePresentKHR");
        const char *path=getenv("PAINT_PRESENT_LOG");
        if (path && log_fd<0) log_fd=open(path,O_CREAT|O_WRONLY|O_APPEND|O_CLOEXEC,0600);
    }
    return result;
}

static VKAPI_ATTR VkResult VKAPI_CALL present(VkQueue queue, const VkPresentInfoKHR *info) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC,&t);
    uint64_t stamp=t.tv_sec*1000000000ULL+t.tv_nsec;
    if (log_fd>=0 && write(log_fd,&stamp,sizeof(stamp))!=sizeof(stamp)) _exit(70);
    return next_present(queue,info);
}

static VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL device_proc(VkDevice dev,const char *name){
    if (!strcmp(name,"vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)device_proc;
    if (!strcmp(name,"vkQueuePresentKHR") && next_present) return (PFN_vkVoidFunction)present;
    return next_device(dev,name);
}

static VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL instance_proc(VkInstance vk,const char *name) {
    if (!strcmp(name,"vkGetInstanceProcAddr")) return (PFN_vkVoidFunction)instance_proc;
    if (!strcmp(name,"vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)device_proc;
    if (!strcmp(name,"vkCreateInstance")) return (PFN_vkVoidFunction)instance_create;
    if (!strcmp(name,"vkCreateDevice")) return (PFN_vkVoidFunction)device_create;
    if (!strcmp(name,"vkQueuePresentKHR")) return (PFN_vkVoidFunction)present;
    return next_instance(vk,name);
}

VKAPI_ATTR VkResult VKAPI_CALL vkNegotiateLoaderLayerInterfaceVersion(VkNegotiateLayerInterface *p) {
    if(p->loaderLayerInterfaceVersion<2) return VK_ERROR_INITIALIZATION_FAILED;
    p->loaderLayerInterfaceVersion=2;
    p->pfnGetInstanceProcAddr=instance_proc;
    p->pfnGetDeviceProcAddr=device_proc;
    p->pfnGetPhysicalDeviceProcAddr=NULL;
    return VK_SUCCESS;
}
