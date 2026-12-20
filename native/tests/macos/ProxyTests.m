// clang -fobjc-arc -Wall -Wextra -Werror -framework Foundation -framework SystemConfiguration native/tests/macos/ProxyTests.m -o /tmp/club-proxy-tests
#import <Foundation/Foundation.h>
#import <SystemConfiguration/SystemConfiguration.h>
#import "../../macos/network/Current.m"
#include <assert.h>

static NSString *path;
static NSString *journalPath(void) { return path; }
static NSMutableDictionary *services;
static NSArray *location;
static BOOL busy, commitError, applyError;
static int commits, applies;

static BOOL mockApply(void) {
    applies++;
    BOOL ok = !applyError;
    applyError = NO;
    return ok;
}

#define CLUB_PROXY_TEST
#define SCPreferencesCreate(a,b,c) ((SCPreferencesRef)CFRetain(CFSTR("prefs")))
#define SCPreferencesLock(p,w) (!busy)
#define SCPreferencesUnlock(p) ((void)(p))
#define SCPreferencesGetValue(p,k) ((void)(p), (__bridge CFDictionaryRef)services)
#define SCPreferencesSetValue(p,k,v) ((services = [(__bridge NSDictionary *)(v) mutableCopy]) != nil)
#define SCNetworkSetCopyCurrent(p) ((SCNetworkSetRef)CFRetain(CFSTR("set")))
#define SCNetworkSetCopyServices(s) CFBridgingRetain(location)
#define SCNetworkServiceCopyAll(p) CFBridgingRetain(services.allKeys)
#define SCNetworkServiceGetServiceID(s) ((CFStringRef)(s))
#define SCNetworkServiceGetEnabled(s) (![( __bridge NSString *)(s) isEqual:@"disabled"])
#define SCNetworkServiceCopyProtocol(s,k) ((SCNetworkProtocolRef)CFRetain(s))
#define SCNetworkProtocolGetConfiguration(p) ((__bridge CFDictionaryRef)services[(__bridge NSString *)(p)])
#define SCNetworkProtocolGetEnabled(p) YES
#define SCNetworkProtocolSetConfiguration(p,d) ((services[(__bridge NSString *)(p)] = [(__bridge NSDictionary *)(d) copy]) != nil)
#define SCPreferencesCommitChanges(p) (++commits, !commitError)
#define SCPreferencesApplyChanges(p) mockApply()
#import "../../macos/network/Proxy.m"

static void test(void) {
    NSDictionary *manual = @{@"op":@"manual", @"port":@7890, @"bypass":@[@"localhost"]};
    NSDictionary *pac = @{@"op":@"pac", @"url":@"http://127.0.0.1:32100/pac"};
    NSDictionary *off = @{@"op":@"off"};
    NSDictionary *base = @{@"HTTPPort":@8080, @"HTTPEnable":@0, @"ExceptionsList":@[@"original"]};
    services = [@{@"disabled":@{}, @"credentials":@{@"SOCKSUser":@"test"},
                  @"foreign":@{@"HTTPEnable":@1, @"HTTPProxy":@"example.org"},
                  @"managed":@{@"PayloadUUID":@"managed"}} mutableCopy];
    for (int i = 0; i < 13; i++) services[@(i).stringValue] = base;
    NSDictionary *original = [services copy];
    location = services.allKeys;
    assert(ClubProxyRecover()[@"ok"]);
    assert(ClubProxyApply((@{@"op":@"pac",@"url":@"http://evil.invalid/pac"}))[@"error"]);
    assert(ClubProxyApply((@{@"op":@"manual",@"port":@65536}))[@"error"]);
    busy = YES;
    assert(ClubProxyApply(manual)[@"error"] && !commits);
    busy = NO;
    assert(ClubProxyApply(manual)[@"ok"] && commits == 1 && applies == 1);
    assert(loadJournal().count == 13);
    assert([effectiveProxy(services[@"0"])[@"port"] isEqual:@7890]);
    assert(ClubProxyReconcile()[@"ok"] && commits == 1);
    assert(ClubProxyApply(pac)[@"ok"] && commits == 2 && applies == 2);
    assert([effectiveProxy(services[@"0"]) isEqual:pac]);
    assert([services[@"0"][@"HTTPPort"] isEqual:@8080]);
    active = nil;
    assert(ClubProxyRecover()[@"ok"] && [services isEqual:original]);
    assert(!loadJournal().count);
    commitError = YES;
    assert(ClubProxyApply(manual)[@"error"] && !loadJournal().count);
    services = [original mutableCopy]; // discard the failed mock preferences session
    commitError = NO;
    applyError = YES;
    assert(ClubProxyApply(manual)[@"error"] && [services isEqual:original]);
    assert(ClubProxyApply(manual)[@"ok"]);
    services[@"new"] = @{};
    location = @[@"new",@"0"];
    assert(ClubProxyReconcile()[@"ok"]);
    assert([services[@"1"] isEqual:base] && [services[@"new"][@"SOCKSPort"] isEqual:@7890]);
    NSMutableDictionary *edit = [services[@"0"] mutableCopy];
    edit[@"HTTPProxy"] = @"example.org";
    edit[@"ExceptionsList"] = @[@"edited"];
    services[@"0"] = edit;
    assert([effectiveProxy(edit)[@"op"] isEqual:@"other"]);
    assert(ClubProxyApply(off)[@"ok"]);
    assert([services[@"0"][@"HTTPProxy"] isEqual:@"example.org"]);
    assert([services[@"0"][@"ExceptionsList"] isEqual:@[@"edited"]]);
    assert(!services[@"0"][@"HTTPSEnable"] && !services[@"0"][@"SOCKSEnable"]);
    assert(!loadJournal().count);
}

int main(void) {
    @autoreleasepool {
        path = [NSTemporaryDirectory() stringByAppendingPathComponent:NSUUID.UUID.UUIDString];
        test();
        puts("Proxy tests passed");
    }
    return 0;
}
