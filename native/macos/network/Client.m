#import "Network.h"
#include <stdatomic.h>
#import <Network/Network.h>
#import <SystemConfiguration/SystemConfiguration.h>

static NSString *physicalPathSignature(nw_path_t path) {
    nw_path_status_t status = nw_path_get_status(path);
    NSMutableArray<NSString *> *parts = [NSMutableArray array];
    [parts addObject:[NSString stringWithFormat:@"s=%d", (int)status]];
    nw_path_enumerate_interfaces(path, ^bool(nw_interface_t iface) {
        if (nw_interface_get_type(iface) == nw_interface_type_loopback) return true;
        const char *name = nw_interface_get_name(iface);
        if (!name || strncmp(name, "utun", 4) == 0) return true;
        [parts addObject:[NSString stringWithFormat:@"i=%u:%s", nw_interface_get_index(iface), name]];
        return true;
    });
    nw_path_enumerate_gateways(path, ^bool(nw_endpoint_t gw) {
        const char *desc = nw_endpoint_copy_address_string(gw);
        if (desc) {
            [parts addObject:[NSString stringWithFormat:@"g=%s", desc]];
            free((void *)desc);
        }
        return true;
    });
    return [parts componentsJoinedByString:@"|"];
}

// Keep observing while the dashboard is hidden, without running any probes.
// Ignore utun/DNS churn and no-op callbacks; only signal when the physical
// network path or gateway actually changes to a new satisfied state.
bool ClubNetworkPathChanged(void) {
    static nw_path_monitor_t monitor;
    static dispatch_once_t once;
    static atomic_bool changed;
    dispatch_once(&once, ^{
        monitor = nw_path_monitor_create();
        nw_path_monitor_set_queue(monitor, dispatch_queue_create(CLUB_NETWORK ".path", NULL));
        __block NSString *lastSatisfied = nil;
        nw_path_monitor_set_update_handler(monitor, ^(nw_path_t path) {
            if (nw_path_get_status(path) != nw_path_status_satisfied) return;
            NSString *sig = physicalPathSignature(path);
            if (lastSatisfied && ![lastSatisfied isEqualToString:sig]) {
                atomic_store(&changed, true);
            }
            lastSatisfied = sig;
        });
        nw_path_monitor_start(monitor);
    });
    return atomic_exchange(&changed, false);
}

char *ClubPrimaryInterface(void) {
    @autoreleasepool {
        SCDynamicStoreRef store = SCDynamicStoreCreate(NULL, CFSTR("ClubNetworkPrimary"), NULL, NULL);
        if (!store) return NULL;
        NSString *iface = nil;
        for (NSString *key in @[@"State:/Network/Global/IPv4", @"State:/Network/Global/IPv6"]) {
            NSDictionary *info = CFBridgingRelease(SCDynamicStoreCopyValue(store, (__bridge CFStringRef)key));
            NSString *candidate = info[@"PrimaryInterface"];
            if ([candidate isKindOfClass:NSString.class] && candidate.length &&
                ![candidate hasPrefix:@"utun"] && ![candidate hasPrefix:@"lo"]) {
                iface = candidate;
                break;
            }
        }
        CFRelease(store);
        return iface ? strdup(iface.UTF8String) : NULL;
    }
}

static xpc_connection_t channel;
static _Atomic(void (*)(void)) onDisconnect;
static atomic_uint_fast64_t generation;
static dispatch_queue_t queue;

void ClubNetworkSetDisconnectHandler(void (*handler)(void)) {
    atomic_store(&onDisconnect, handler);
}

static char *errorText(NSString *reason) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:@{@"error":reason} options:0 error:NULL];
    return strndup(data.bytes, data.length);
}

// A single connection owns the lease. Never replay a mutation on a fresh
// connection after an uncertain reply; dropping the old connection undoes it.
char *ClubNetworkRequest(const char *json, int *outFD) {
    @autoreleasepool {
        if (outFD) *outFD = -1;
        static dispatch_once_t once;
        dispatch_once(&once, ^{ queue = dispatch_queue_create(CLUB_NETWORK ".client", NULL); });
        __block char *response = NULL;
        dispatch_sync(queue, ^{
            if (!channel) {
                NSString *requirement = ClubRequirement(@CLUB_NETWORK);
                if (!requirement) return;
                channel = xpc_connection_create_mach_service(CLUB_NETWORK, NULL, XPC_CONNECTION_MACH_SERVICE_PRIVILEGED);
                if (!channel || xpc_connection_set_peer_code_signing_requirement(channel, requirement.UTF8String)) {
                    channel = nil;
                    return;
                }
                uint64_t id = ++generation;
                xpc_connection_set_event_handler(channel, ^(xpc_object_t event) {
                    if (xpc_get_type(event) != XPC_TYPE_ERROR || id != generation) return;
                    dispatch_async(queue, ^{
                        if (id != generation) return;
                        ++generation;
                        xpc_connection_cancel(channel);
                        channel = nil;
                        void (*callback)(void) = atomic_load(&onDisconnect);
                        if (callback) callback();
                    });
                });
                xpc_connection_resume(channel);
            }
            xpc_object_t request = xpc_dictionary_create(NULL, NULL, 0);
            xpc_dictionary_set_string(request, "request", json);
            dispatch_semaphore_t ready = dispatch_semaphore_create(0);
            __block xpc_object_t reply;
            xpc_connection_send_message_with_reply(channel, request, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^(xpc_object_t value) {
                reply = value;
                dispatch_semaphore_signal(ready);
            });
            if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC)) ||
                xpc_get_type(reply) != XPC_TYPE_DICTIONARY) {
                xpc_connection_cancel(channel);
                ++generation;
                channel = nil;
                void (*callback)(void) = atomic_load(&onDisconnect);
                if (callback) callback();
                return;
            }
            const char *result = xpc_dictionary_get_string(reply, "result");
            if (result) response = strdup(result);
            if (outFD && xpc_dictionary_get_value(reply, "device"))
                *outFD = xpc_dictionary_dup_fd(reply, "device");
        });
        return response ?: errorText(@"无法连接已签名的 Clash Club 网络服务，请检查系统设置中的后台项目授权");
    }
}

void ClubKeepBackgroundActive(bool active) {
    @autoreleasepool {
        static dispatch_queue_t activityQueue;
        static id<NSObject> activity = nil;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            activityQueue = dispatch_queue_create(CLUB_NETWORK ".activity", DISPATCH_QUEUE_SERIAL);
        });
        dispatch_sync(activityQueue, ^{
            if (active && !activity) {
                activity = [[NSProcessInfo processInfo]
                    beginActivityWithOptions:(NSActivityUserInitiatedAllowingIdleSystemSleep | NSActivityLatencyCritical)
                    reason:@"Proxy core or system proxy active"];
            } else if (!active && activity) {
                [[NSProcessInfo processInfo] endActivity:activity];
                activity = nil;
            }
        });
    }
}
