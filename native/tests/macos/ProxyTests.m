// clang -fobjc-arc -Wall -Wextra -Werror -framework Foundation -framework SystemConfiguration native/tests/macos/ProxyTests.m -o /tmp/club-proxy-tests
#import <Foundation/Foundation.h>
#import <SystemConfiguration/SystemConfiguration.h>
#import "../../macos/network/Current.m"
#include <assert.h>
#include <time.h>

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

static double timedApply(NSDictionary *request) {
    uint64_t start = clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW);
    NSDictionary *result = ClubProxyApply(request);
    uint64_t elapsed = clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) - start;
    assert([result[@"ok"] boolValue]);
    return elapsed / 1e6;
}

static void report(NSUInteger count, const char *action, NSArray<NSNumber *> *samples) {
    NSArray<NSNumber *> *sorted = [samples sortedArrayUsingSelector:@selector(compare:)];
    printf("services=%zu action=%s n=%zu median_ms=%.3f min_ms=%.3f max_ms=%.3f\n",
           (size_t)count, action, (size_t)sorted.count, sorted[sorted.count / 2].doubleValue,
           sorted.firstObject.doubleValue, sorted.lastObject.doubleValue);
}

// Measure the batch and on-disk journal only. No XPC or configd wait.
static void benchmark(NSUInteger count) {
    NSDictionary *manual = @{@"op":@"manual", @"port":@7890,
        @"bypass":@[@"localhost", @"127.0.0.1", @"192.168.0.0/16", @"10.0.0.0/8",
                    @"172.16.0.0/12", @"*.local", @"<local>"]};
    NSDictionary *off = @{@"op":@"off"};
    services = [NSMutableDictionary dictionary];
    for (NSUInteger i = 0; i < count; i++)
        services[@(i).stringValue] = @{@"HTTPPort":@8080, @"HTTPEnable":@0,
                                       @"ExceptionsList":@[@"original"]};
    NSDictionary *original = [services copy];
    location = services.allKeys;
    NSMutableArray *onTimes = [NSMutableArray array], *offTimes = [NSMutableArray array];
    for (int i = -3; i < 31; i++) {
        @autoreleasepool {
            int before = commits;
            double on = timedApply(manual);
            assert(loadJournal().count == count && commits == before + 1 && applies == commits);
            for (NSString *key in location)
                assert([effectiveProxy(services[key])[@"port"] isEqual:@7890]);
            double restore = timedApply(off);
            assert(!loadJournal().count && [services isEqual:original]);
            assert(commits == before + 2 && applies == commits);
            if (i >= 0) {
                [onTimes addObject:@(on)];
                [offTimes addObject:@(restore)];
            }
        }
    }
    report(count, "manual", onTimes);
    report(count, "off", offTimes);
}

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        path = [NSTemporaryDirectory() stringByAppendingPathComponent:NSUUID.UUID.UUIDString];
        if (argc == 2 && !strcmp(argv[1], "--benchmark")) {
            benchmark(7);
            benchmark(13);
            return 0;
        }
        test();
        puts("Proxy tests passed");
    }
    return 0;
}
