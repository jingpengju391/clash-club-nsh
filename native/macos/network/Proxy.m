#import "Proxy.h"
#import <SystemConfiguration/SystemConfiguration.h>
#include <sys/stat.h>
#include <unistd.h>
#include <errno.h>

static NSDictionary *active;
static NSMutableSet *relinquished;

static NSDictionary *failure(NSString *message) {
    return @{@"error":message};
}

static BOOL valid(NSDictionary *r) {
    if ([r[@"op"] isEqual:@"off"]) return YES;
    if ([r[@"op"] isEqual:@"pac"]) {
        NSString *url = r[@"url"];
        if (![url isKindOfClass:NSString.class]) return NO;
        NSNumber *port = [NSURLComponents componentsWithString:url].port;
        return port.integerValue > 0 && port.integerValue <= 65535 &&
            [url isEqual:[NSString stringWithFormat:@"http://127.0.0.1:%@/pac",port]];
    }
    NSNumber *port = r[@"port"];
    NSArray *bypass = r[@"bypass"] ?: @[];
    if (![r[@"op"] isEqual:@"manual"] || ![port isKindOfClass:NSNumber.class] ||
        port.intValue < 1 || port.intValue > 65535 || ![port isEqual:@(port.intValue)] ||
        ![bypass isKindOfClass:NSArray.class] || bypass.count > 1024) return NO;
    for (NSString *item in bypass)
        if (![item isKindOfClass:NSString.class] || !item.length || item.length > 255 ||
            [item rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound) return NO;
    return YES;
}

static BOOL eligible(NSDictionary *d) {
    for (NSString *key in @[@"HTTPEnable",@"HTTPSEnable",@"SOCKSEnable",
                            @"ProxyAutoConfigEnable",@"ProxyAutoDiscoveryEnable"])
        if (d[key] && ![d[key] isEqual:@0]) return NO;
    for (NSString *key in @[@"HTTPUser",@"HTTPSUser",@"SOCKSUser",@"HTTPPassword",
                            @"HTTPSPassword",@"SOCKSPassword",@"ProxyAutoConfigJavaScript",
                            @"PayloadUUID",@"__MANAGED__"])
        if (d[key]) return NO;
    return YES;
}

static NSDictionary *settings(NSDictionary *r) {
    if ([r[@"op"] isEqual:@"pac"])
        return @{@"ProxyAutoConfigEnable":@1, @"ProxyAutoConfigURLString":r[@"url"]};
    return @{@"HTTPEnable":@1, @"HTTPProxy":@"127.0.0.1", @"HTTPPort":r[@"port"],
             @"HTTPSEnable":@1, @"HTTPSProxy":@"127.0.0.1", @"HTTPSPort":r[@"port"],
             @"SOCKSEnable":@1, @"SOCKSProxy":@"127.0.0.1", @"SOCKSPort":r[@"port"],
             @"ExceptionsList":r[@"bypass"] ?: @[]};
}

static NSDictionary *subset(NSDictionary *d, NSArray *keys) {
    NSMutableDictionary *out = [NSMutableDictionary dictionary];
    for (NSString *key in keys) out[key] = d[key];
    return out;
}

// Keep each endpoint together: reverting a port without its host can redirect traffic.
static BOOL undo(NSMutableDictionary *d, NSDictionary *entry) {
    NSDictionary *after = entry[@"after"];
    BOOL intact = YES;
    for (NSArray *keys in @[@[@"HTTPEnable",@"HTTPProxy",@"HTTPPort"],
                             @[@"HTTPSEnable",@"HTTPSProxy",@"HTTPSPort"],
                             @[@"SOCKSEnable",@"SOCKSProxy",@"SOCKSPort"],
                             @[@"ProxyAutoConfigEnable",@"ProxyAutoConfigURLString"],
                             @[@"ExceptionsList"]]) {
        if (!after[keys.firstObject]) continue;
        if (![subset(d, keys) isEqual:subset(after, keys)]) {
            intact = NO;
            continue;
        }
        for (NSString *key in keys) d[key] = entry[@"before"][key];
    }
    return intact;
}

#ifndef CLUB_PROXY_TEST
static NSString *journalPath(void) {
    return @"/private/var/db/org.clash-club.proxy.plist";
}
#endif

static NSDictionary *loadJournal(void) {
    NSString *path = journalPath();
    struct stat st;
    if (lstat(path.fileSystemRepresentation, &st)) return errno == ENOENT ? @{} : nil;
    if (!S_ISREG(st.st_mode) || st.st_uid != geteuid() || (st.st_mode & 0077)) return nil;
    return [NSDictionary dictionaryWithContentsOfURL:[NSURL fileURLWithPath:path] error:NULL];
}

static BOOL saveJournal(NSDictionary *state) {
    NSString *path = journalPath();
    if (!state.count) return !unlink(path.fileSystemRepresentation) || errno == ENOENT;
    NSData *data = [NSPropertyListSerialization dataWithPropertyList:state
        format:NSPropertyListBinaryFormat_v1_0 options:0 error:NULL];
    if (!data) return NO;
    char *temp = strdup([[path stringByAppendingString:@".XXXXXX"] fileSystemRepresentation]);
    if (!temp) return NO;
    int fd = mkstemp(temp);
    BOOL ok = NO;
    if (fd >= 0) {
        ok = write(fd, data.bytes, data.length) == (ssize_t)data.length && !fsync(fd);
        if (close(fd) || !ok || rename(temp, path.fileSystemRepresentation)) {
            unlink(temp);
            ok = NO;
        }
    }
    free(temp);
    return ok;
}

static NSDictionary *update(SCPreferencesRef prefs, NSDictionary *request, BOOL reconcile) {
    NSDictionary *prior = loadJournal();
    if (!prior) return failure(@"无法读取系统代理恢复记录");
    SCNetworkSetRef set = SCNetworkSetCopyCurrent(prefs);
    NSArray *current = set ? CFBridgingRelease(SCNetworkSetCopyServices(set)) : nil;
    if (set) CFRelease(set);
    NSArray *all = CFBridgingRelease(SCNetworkServiceCopyAll(prefs));
    if (!all || (request && !current)) return failure(@"无法读取网络服务");
    NSMutableSet *ids = [NSMutableSet set];
    for (id service in current)
        [ids addObject:(__bridge NSString *)SCNetworkServiceGetServiceID((__bridge SCNetworkServiceRef)service)];

    NSMutableDictionary *next = [NSMutableDictionary dictionary];
    NSMutableDictionary *pending = [prior mutableCopy];
    NSMutableSet *excluded = reconcile ? [relinquished mutableCopy] : [NSMutableSet set];
    NSDictionary *target = request ? settings(request) : nil;
    CFPropertyListRef raw = SCPreferencesGetValue(prefs, kSCPrefNetworkServices);
    NSDictionary *original = raw ? CFBridgingRelease(CFPropertyListCreateDeepCopy(
        NULL, raw, kCFPropertyListImmutable)) : nil;
    if (!original) return failure(@"无法备份网络服务");
    BOOL changed = NO;
    for (id obj in all) {
        SCNetworkServiceRef service = (__bridge SCNetworkServiceRef)obj;
        NSString *key = (__bridge NSString *)SCNetworkServiceGetServiceID(service);
        BOOL selected = request && [ids containsObject:key] && SCNetworkServiceGetEnabled(service);
        NSDictionary *metadata = original[key];
        NSString *type = metadata[@"Interface"][@"Type"];
        if (metadata[@"PayloadUUID"] || metadata[@"__MANAGED__"] ||
            [type isEqual:@"VPN"] || [type isEqual:@"IPSec"]) selected = NO;
        if (!selected && !prior[key]) continue;
        SCNetworkProtocolRef proto = SCNetworkServiceCopyProtocol(service,kSCNetworkProtocolTypeProxies);
        if (!proto) {
            if (prior[key]) return failure(@"无法恢复网络服务的代理配置");
            continue;
        }
        NSDictionary *old = (__bridge NSDictionary *)SCNetworkProtocolGetConfiguration(proto) ?: @{};
        NSMutableDictionary *d = [old mutableCopy];
        for (NSDictionary *entry in prior[key])
            if (!undo(d, entry)) [excluded addObject:key];
        if (selected && SCNetworkProtocolGetEnabled(proto) && ![excluded containsObject:key] && eligible(d)) {
            NSDictionary *entry = @{@"before":subset(d,target.allKeys), @"after":target};
            next[key] = @[entry];
            pending[key] = [@[entry] arrayByAddingObjectsFromArray:prior[key] ?: @[]];
            [d addEntriesFromDictionary:target];
        }
        BOOL differs = ![old isEqual:d];
        BOOL ok = !differs || SCNetworkProtocolSetConfiguration(proto,(__bridge CFDictionaryRef)d);
        CFRelease(proto);
        if (!ok) return failure(@"无法修改网络服务的代理配置");
        changed |= differs;
    }
    if (request && !next.count && !reconcile) return failure(@"没有可接管的网络服务，请检查现有代理");
    if (changed) {
        // A crash on either side of Commit must leave enough information to undo
        // both the incoming and outgoing settings, including a PAC mode switch.
        if (!saveJournal(pending)) return failure(@"无法保存系统代理恢复记录");
        if (!SCPreferencesCommitChanges(prefs)) {
            saveJournal(prior);
            return failure(@"无法提交系统代理设置");
        }
        if (!SCPreferencesApplyChanges(prefs)) {
            if (SCPreferencesSetValue(prefs,kSCPrefNetworkServices,(__bridge CFDictionaryRef)original) &&
                SCPreferencesCommitChanges(prefs) && SCPreferencesApplyChanges(prefs)) saveJournal(prior);
            return failure(@"无法应用系统代理设置");
        }
    }
    // A terminating service can die after committing a release but before Apply.
    if (!request && prior.count && !changed && !SCPreferencesApplyChanges(prefs))
        return failure(@"无法重新应用已恢复的代理设置");
    if ((changed || ![next isEqual:prior]) && !saveJournal(next))
        return failure(@"无法更新系统代理恢复记录");
    active = [request copy];
    relinquished = excluded;
    return @{@"ok":@YES};
}

static NSDictionary *run(NSDictionary *request, BOOL reconcile) {
    SCPreferencesRef prefs = SCPreferencesCreate(NULL,CFSTR("Clash Club"),NULL);
    if (!prefs) return failure(@"无法访问系统网络配置");
    NSDictionary *result;
    if (SCPreferencesLock(prefs,false)) {
        result = update(prefs,request,reconcile);
        SCPreferencesUnlock(prefs);
    } else result = failure(@"系统网络配置忙，请重试");
    CFRelease(prefs);
    return result;
}

NSDictionary *ClubProxyRecover(void) {
    if (!active && access(journalPath().fileSystemRepresentation,F_OK) && errno == ENOENT)
        return @{@"ok":@YES};
    return run(nil,NO);
}

NSDictionary *ClubProxyApply(NSDictionary *request) {
    if (!valid(request)) return failure(@"系统代理参数无效");
    return [request[@"op"] isEqual:@"off"] ? ClubProxyRecover() : run(request,NO);
}

NSDictionary *ClubProxyReconcile(void) {
    return active ? run(active,YES) : @{@"ok":@YES};
}
