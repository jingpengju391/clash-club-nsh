#import "Network.h"
#import "Proxy.h"
#import "Tun.h"
#import <SystemConfiguration/SystemConfiguration.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#import <IOKit/IOMessage.h>
#include <libproc.h>
#include <signal.h>
#include <unistd.h>

// All state is confined to the main dispatch queue, including logout and wake.
static xpc_connection_t proxyOwner, tunOwner;
static SecRequirementRef appRequirement, workerRequirement;
static dispatch_source_t idle, changes;
static BOOL stopping, cleanupPending;
static io_connect_t power;

static NSDictionary *error(NSString *message) { return @{@"error":message}; }
// The signed worker also has a standalone CLI. Only a direct child of the
// signed GUI may acquire a device. The worker itself is verified per message.
static BOOL launchedByApp(pid_t pid, uid_t uid) {
    struct proc_bsdinfo info;
    if (pid <= 1 ||
        proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof(info)) != sizeof(info) ||
        info.pbi_uid != uid || info.pbi_ppid <= 1) return NO;
    NSDictionary *attrs = @{(__bridge NSString *)kSecGuestAttributePid:@(info.pbi_ppid)};
    SecCodeRef parent = NULL;
    if (SecCodeCopyGuestWithAttributes(NULL, (__bridge CFDictionaryRef)attrs, 0, &parent)) return NO;
    OSStatus status = SecCodeCheckValidity(parent, kSecCSDefaultFlags, appRequirement);
    CFRelease(parent);
    return status == errSecSuccess;
}

static BOOL allowed(xpc_object_t message, xpc_connection_t peer, BOOL worker) {
    uid_t uid = 0;
    CFStringRef user = SCDynamicStoreCopyConsoleUser(NULL, &uid, NULL);
    if (!user) return NO;
    CFRelease(user);
    if (!uid || uid != xpc_connection_get_euid(peer)) return NO;
    SecCodeRef code = NULL;
    if (SecCodeCreateWithXPCMessage(message, kSecCSDefaultFlags, &code)) return NO;
    OSStatus status = SecCodeCheckValidity(code, kSecCSDefaultFlags,
                                            worker ? workerRequirement : appRequirement);
    BOOL valid = status == errSecSuccess && (!worker || launchedByApp(xpc_connection_get_pid(peer), uid));
    CFRelease(code);
    return valid;
}

static void schedule(dispatch_source_t timer, int64_t delay) {
    dispatch_source_set_timer(timer, dispatch_time(DISPATCH_TIME_NOW, delay), DISPATCH_TIME_FOREVER, NSEC_PER_MSEC * 30);
}

static void releasePeer(xpc_connection_t peer) {
    if (proxyOwner && (!peer || peer == proxyOwner)) {
        proxyOwner = nil;
        cleanupPending = ClubProxyRecover()[@"error"] != nil;
        if (cleanupPending) schedule(changes, NSEC_PER_SEC);
    }
    if (tunOwner && (!peer || peer == tunOwner)) {
        tunOwner = nil;
        ClubTunClose();
    }
    if (!proxyOwner && !tunOwner) schedule(idle, 15 * NSEC_PER_SEC);
}

static NSDictionary *perform(xpc_connection_t peer, xpc_object_t message, int *fd) {
    const char *json = xpc_dictionary_get_string(message, "request");
    if (!json || strlen(json) > 1024 * 1024) return error(@"网络请求无效");
    NSData *bytes = [NSData dataWithBytesNoCopy:(void *)json length:strlen(json) freeWhenDone:NO];
    NSDictionary *r = [NSJSONSerialization JSONObjectWithData:bytes options:0 error:NULL];
    if (![r isKindOfClass:NSDictionary.class] || ![r[@"op"] isKindOfClass:NSString.class])
        return error(@"网络请求格式错误");
    NSString *op = r[@"op"];
    BOOL tun = [op hasPrefix:@"tun."];
    if (!allowed(message, peer, tun)) return error(@"网络请求身份验证失败");
    if (tun) {
        if (tunOwner && tunOwner != peer) return error(@"虚拟网卡正由另一内核使用");
        if ([op isEqual:@"tun.open"]) {
            NSDictionary *reply = ClubTunOpen(r, fd);
            if (reply[@"ok"]) tunOwner = peer;
            return reply;
        }
        if ([op isEqual:@"tun.activate"] && tunOwner == peer) return ClubTunActivate();
        if ([op isEqual:@"tun.close"]) {
            tunOwner = nil;
            return ClubTunClose();
        }
        return error(@"未建立虚拟网卡会话");
    }
    if (proxyOwner && proxyOwner != peer) return error(@"代理正由另一个会话使用");
    if (cleanupPending) {
        cleanupPending = ClubProxyRecover()[@"error"] != nil;
        if (cleanupPending) return error(@"正在恢复之前的代理设置");
    }
    NSDictionary *reply = ClubProxyApply(r);
    if (reply[@"ok"]) proxyOwner = [op isEqual:@"off"] ? nil : peer;
    else if (!proxyOwner) {
        cleanupPending = ClubProxyRecover()[@"error"] != nil;
        if (cleanupPending) schedule(changes, NSEC_PER_SEC);
    }
    return reply;
}

static void handle(xpc_connection_t peer, xpc_object_t message) {
    if (xpc_get_type(message) == XPC_TYPE_ERROR) {
        releasePeer(peer);
        return;
    }
    if (xpc_get_type(message) != XPC_TYPE_DICTIONARY) return;
    xpc_object_t reply = xpc_dictionary_create_reply(message);
    if (!reply) return;
    int fd = -1;
    NSDictionary *result = perform(peer, message, &fd);
    NSData *data = [NSJSONSerialization dataWithJSONObject:result options:0 error:NULL];
    NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    xpc_dictionary_set_string(reply, "result", text.UTF8String);
    if (fd >= 0) {
        xpc_dictionary_set_fd(reply, "device", fd);
        close(fd);
    }
    xpc_connection_send_message(peer, reply);
    schedule(idle, 15 * NSEC_PER_SEC);
}

static void changed(SCDynamicStoreRef store, CFArrayRef keys, void *ctx) {
    (void)store; (void)keys; (void)ctx;
    schedule(changes, 200 * NSEC_PER_MSEC);
}

static void powerChanged(void *ctx, io_service_t service, natural_t type, void *id) {
    (void)ctx; (void)service;
    if (type == kIOMessageSystemHasPoweredOn) schedule(changes, 500 * NSEC_PER_MSEC);
    if (type == kIOMessageCanSystemSleep || type == kIOMessageSystemWillSleep)
        IOAllowPowerChange(power, (long)id);
}

static void reconcile(void) {
    uid_t user = 0;
    CFStringRef console = SCDynamicStoreCopyConsoleUser(NULL, &user, NULL);
    if (console) CFRelease(console);
    if (cleanupPending) cleanupPending = ClubProxyRecover()[@"error"] != nil;
    if (cleanupPending) schedule(changes, NSEC_PER_SEC);
    if (proxyOwner && (user != xpc_connection_get_euid(proxyOwner) || ClubProxyReconcile()[@"error"])) {
        xpc_connection_cancel(proxyOwner);
        releasePeer(proxyOwner);
    }
    if (tunOwner && (user != xpc_connection_get_euid(tunOwner) || ClubTunReconcile()[@"error"])) {
        xpc_connection_cancel(tunOwner);
        releasePeer(tunOwner);
    }
}

static BOOL requirement(NSString *identifier, SecRequirementRef *ref) {
    NSString *rule = ClubRequirement(identifier);
    return rule && !SecRequirementCreateWithString((__bridge CFStringRef)rule, kSecCSDefaultFlags, ref);
}

int main(void) {
    @autoreleasepool {
        if (geteuid() != 0 || !requirement(@"org.clash.club", &appRequirement) ||
            !requirement(@"org.clash.club.core", &workerRequirement)) return 1;
        dispatch_queue_t q = dispatch_get_main_queue();
        idle = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, q);
        dispatch_source_set_event_handler(idle, ^{
            if (!proxyOwner && !tunOwner && !cleanupPending) exit(0);
            if (cleanupPending) schedule(idle, 15 * NSEC_PER_SEC);
        });
        dispatch_resume(idle);
        schedule(idle, 15 * NSEC_PER_SEC);
        changes = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, q);
        dispatch_source_set_event_handler(changes, ^{ @autoreleasepool { reconcile(); } });
        dispatch_resume(changes);
        cleanupPending = ClubProxyRecover()[@"error"] != nil;
        if (cleanupPending) schedule(changes, NSEC_PER_SEC);
        ClubTunRecover();
        SCDynamicStoreRef store = SCDynamicStoreCreate(NULL, CFSTR("ClubNetwork"), changed, NULL);
        NSArray *keys = @[@"State:/Network/Global/IPv4", @"State:/Network/Global/IPv6",
                          @"State:/Users/ConsoleUser", @"Setup:/Network/Global/Proxies", @"Setup:"];
        NSArray *patterns = @[@"Setup:/Network/Service/[^/]+/Proxies", @"State:/Network/Interface/[^/]+/Link"];
        if (!store || !SCDynamicStoreSetNotificationKeys(store, (__bridge CFArrayRef)keys,
             (__bridge CFArrayRef)patterns) || !SCDynamicStoreSetDispatchQueue(store, q)) return 1;
        IONotificationPortRef port = NULL;
        io_object_t notifier;
        power = IORegisterForSystemPower(NULL, &port, powerChanged, &notifier);
        if (power) IONotificationPortSetDispatchQueue(port, q);
        signal(SIGTERM, SIG_IGN);
        static dispatch_source_t term;
        term = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, SIGTERM, 0, q);
        dispatch_source_set_event_handler(term, ^{
            stopping = YES;
            releasePeer(nil);
            exit(cleanupPending ? 1 : 0);
        });
        dispatch_resume(term);
        static xpc_connection_t listener;
        listener = xpc_connection_create_mach_service(CLUB_NETWORK, q, XPC_CONNECTION_MACH_SERVICE_LISTENER);
        if (!listener) return 1;
        xpc_connection_set_event_handler(listener, ^(xpc_object_t object) {
            if (stopping || xpc_get_type(object) != XPC_TYPE_CONNECTION) return;
            xpc_connection_t peer = (xpc_connection_t)object;
            xpc_connection_set_target_queue(peer, q);
            xpc_connection_set_event_handler(peer, ^(xpc_object_t event) {
                @autoreleasepool { handle(peer, event); }
            });
            xpc_connection_resume(peer);
        });
        xpc_connection_resume(listener);
    }
    dispatch_main();
}
