#import "Network.h"
#include <stdatomic.h>
#import <Network/Network.h>

// Keep observing while the dashboard is hidden, without running any probes.
bool ClubNetworkPathChanged(void) {
    static nw_path_monitor_t monitor;
    static dispatch_once_t once;
    static atomic_bool changed;
    dispatch_once(&once, ^{
        monitor = nw_path_monitor_create();
        nw_path_monitor_set_queue(monitor, dispatch_queue_create(CLUB_NETWORK ".path", NULL));
        __block bool initialized = false;
        nw_path_monitor_set_update_handler(monitor, ^(nw_path_t path) {
            (void)path;
            if (initialized) atomic_store(&changed, true);
            initialized = true;
        });
        nw_path_monitor_start(monitor);
    });
    return atomic_exchange(&changed, false);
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
