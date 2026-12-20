#import "Tun.h"
#import <SystemConfiguration/SystemConfiguration.h>
#include <arpa/inet.h>
#include <fcntl.h>
#include <net/if.h>
#include <net/if_dl.h>
#include <net/if_utun.h>
#include <net/route.h>
#include <netinet6/in6_var.h>
#include <sys/ioctl.h>
#include <sys/kern_control.h>
#include <sys/socket.h>
#include <sys/sockio.h>
#include <sys/sys_domain.h>
#include <sys/sysctl.h>
#include <unistd.h>

typedef struct {
    uint8_t family, bits, ip[16];
} Prefix;

static int deviceFD = -1;
static unsigned deviceIndex;
static NSString *deviceName;
static NSSet<NSData *> *routes;
static NSArray<NSString *> *servers;
static SCDynamicStoreRef dnsStore;
static NSString *dnsKey;
static BOOL active;

static NSDictionary *failure(NSString *reason) {
    return @{@"error":reason};
}

static NSDictionary *systemError(NSString *action) {
    return failure([NSString stringWithFormat:@"%@: %s", action, strerror(errno)]);
}

static uint8_t maskByte(int bits) {
    return bits >= 8 ? 255 : bits <= 0 ? 0 : (uint8_t)(255 << (8 - bits));
}

static BOOL parse(NSString *s, Prefix *out) {
    if (![s isKindOfClass:NSString.class] || s.length > INET6_ADDRSTRLEN + 4 ||
        !s.UTF8String || strlen(s.UTF8String) != s.length) return NO;
    NSArray<NSString *> *parts = [s componentsSeparatedByString:@"/"];
    if (parts.count != 2) return NO;
    NSInteger bits = parts[1].integerValue;
    if (bits < 0 || bits > 128 || ![parts[1] isEqual:@(bits).stringValue]) return NO;
    Prefix p = {.bits = (uint8_t)bits};
    if (inet_pton(AF_INET, parts[0].UTF8String, p.ip) == 1 && bits <= 32) p.family = AF_INET;
    else if (inet_pton(AF_INET6, parts[0].UTF8String, p.ip) == 1) p.family = AF_INET6;
    else return NO;
    *out = p;
    return YES;
}

static NSData *routeKey(Prefix p) {
    for (int i = 0; i < 16; i++) p.ip[i] &= maskByte(p.bits - i * 8);
    return [NSData dataWithBytes:&p length:sizeof(p)];
}

// Darwin numbers kernel control units from one. Zero requests a free unit.
static BOOL requestedUnit(NSString *device, uint32_t *unit) {
    *unit = 0;
    if (!device) return YES;
    if (![device isKindOfClass:NSString.class] || ![device hasPrefix:@"utun"] ||
        device.length < 5 || device.length >= IFNAMSIZ) return NO;
    NSString *suffix = [device substringFromIndex:4];
    NSInteger number = suffix.integerValue;
    if (number < 0 || number > UINT16_MAX || ![suffix isEqual:@(number).stringValue]) return NO;
    *unit = (uint32_t)number + 1;
    return YES;
}

// The worker uses Concord's plan_desktop, including dynamic route exclusions.
// Never modify an existing device, use an external resolver or set a default that
// would displace the physical link. Split an explicit /0 into two /1 routes.
static NSSet<NSData *> *validate(NSDictionary *r) {
    if (![r isKindOfClass:NSDictionary.class]) return nil;
    NSArray *addresses = r[@"address"], *destinations = r[@"routes"], *dns = r[@"dns"];
    NSNumber *mtu = r[@"mtu"];
    if (![addresses isKindOfClass:NSArray.class] || !addresses.count || addresses.count > 2 ||
        ![destinations isKindOfClass:NSArray.class] || destinations.count > 16384 ||
        ![dns isKindOfClass:NSArray.class] || dns.count > addresses.count ||
        ![mtu isKindOfClass:NSNumber.class] || mtu.integerValue < 576 || mtu.integerValue > 65535 ||
        mtu.doubleValue != mtu.integerValue) return nil;
    NSMutableSet *families = [NSMutableSet set], *peers = [NSMutableSet set], *plan = [NSMutableSet set];
    for (NSString *s in addresses) {
        Prefix p;
        if (!parse(s, &p) || [families containsObject:@(p.family)]) return nil;
        [families addObject:@(p.family)];
        if (p.family == AF_INET) {
            if (p.bits != 30 || !p.ip[0] || p.ip[0] == 127 || p.ip[0] >= 224 ||
                (p.ip[0] == 169 && p.ip[1] == 254)) return nil;
        } else if (![s isEqual:@"fdfe:dcba:9876::1/126"] || mtu.integerValue < 1280) return nil;
        // Point-to-point IPv4 attaches only its peer host route by default.
        [plan addObject:routeKey(p)];
        int last = p.family == AF_INET ? 3 : 15;
        if ((p.ip[last] & 3) != 3) {
            p.ip[last]++;
            char buf[INET6_ADDRSTRLEN];
            if (!inet_ntop(p.family, p.ip, buf, sizeof(buf))) return nil;
            [peers addObject:@(buf)];
        }
    }
    if (dns.count && (dns.count != peers.count || ![[NSSet setWithArray:dns] isEqual:peers])) return nil;
    for (NSString *s in destinations) {
        Prefix p;
        if (!parse(s, &p) || ![families containsObject:@(p.family)]) return nil;
        if (p.bits == 0) {
            p.bits = 1;
            p.ip[0] = 0;
            [plan addObject:routeKey(p)];
            p.ip[0] = 128;
        }
        [plan addObject:routeKey(p)];
    }
    return plan;
}

static int openDevice(char name[IFNAMSIZ], uint32_t unit) {
    int fd = socket(PF_SYSTEM, SOCK_DGRAM, SYSPROTO_CONTROL);
    if (fd < 0) return -1;
    struct ctl_info info = {.ctl_name = UTUN_CONTROL_NAME};
    struct sockaddr_ctl addr = {.sc_len = sizeof(addr), .sc_family = AF_SYSTEM,
                                .ss_sysaddr = AF_SYS_CONTROL, .sc_unit = unit};
    socklen_t size = IFNAMSIZ;
    if (fcntl(fd, F_SETFD, FD_CLOEXEC) == 0 && ioctl(fd, CTLIOCGINFO, &info) == 0) {
        addr.sc_id = info.ctl_id;
        if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) == 0 &&
            getsockopt(fd, SYSPROTO_CONTROL, UTUN_OPT_IFNAME, name, &size) == 0 &&
            size <= IFNAMSIZ && memchr(name, 0, IFNAMSIZ) && !strncmp(name, "utun", 4)) return fd;
    }
    int err = errno;
    close(fd);
    errno = err;
    return -1;
}

static size_t address(void *buffer, Prefix p, BOOL mask) {
    if (mask) for (int i = 0; i < 16; ++i) p.ip[i] = maskByte(p.bits - 8*i);
    if (p.family == AF_INET) {
        struct sockaddr_in ip = {.sin_len = sizeof(ip), .sin_family = AF_INET};
        memcpy(&ip.sin_addr, p.ip, 4);
        memcpy(buffer, &ip, sizeof(ip));
        return sizeof(ip);
    }
    struct sockaddr_in6 ip = {.sin6_len = sizeof(ip), .sin6_family = AF_INET6};
    memcpy(&ip.sin6_addr, p.ip, 16);
    memcpy(buffer, &ip, sizeof(ip));
    return sizeof(ip);
}

static BOOL configure(const char *name, NSDictionary *r) {
    int fd = socket(AF_INET, SOCK_DGRAM, 0);
    if (fd < 0) return NO;
    struct ifreq req = {0};
    strlcpy(req.ifr_name, name, IFNAMSIZ);
    req.ifr_mtu = [r[@"mtu"] intValue];
    BOOL ok = ioctl(fd, SIOCSIFMTU, &req) == 0;
    for (NSString *s in r[@"address"]) {
        Prefix p;
        if (!ok || !parse(s, &p)) break;
        if (p.family == AF_INET) {
            struct ifaliasreq a = {0};
            strlcpy(a.ifra_name, name, IFNAMSIZ);
            address(&a.ifra_addr, p, NO);
            address(&a.ifra_mask, p, YES);
            p.ip[3] |= 3;
            address(&a.ifra_broadaddr, p, NO);
            ok = ioctl(fd, SIOCAIFADDR, &a) == 0;
        } else {
            struct in6_aliasreq a = {0};
            strlcpy(a.ifra_name, name, IFNAMSIZ);
            address(&a.ifra_addr, p, NO);
            address(&a.ifra_prefixmask, p, YES);
            a.ifra_flags = IN6_IFF_NODAD;
            a.ifra_lifetime.ia6t_pltime = a.ifra_lifetime.ia6t_vltime = UINT32_MAX;
            int v6 = socket(AF_INET6, SOCK_DGRAM, 0);
            ok = v6 >= 0 && ioctl(v6, SIOCAIFADDR_IN6, &a) == 0;
            if (v6 >= 0) close(v6);
        }
    }
    ok = ok && ioctl(fd, SIOCGIFFLAGS, &req) == 0;
    req.ifr_flags |= IFF_UP;
    ok = ok && ioctl(fd, SIOCSIFFLAGS, &req) == 0;
    int err = errno;
    close(fd);
    errno = err;
    return ok;
}

// Darwin pads routing socket addresses to 32 bits, even on arm64. A netmask
// can omit its family and trailing zero bytes in NET_RT_DUMP.
static NSData *destination(const struct rt_msghdr *h) {
    const uint8_t *p = (const uint8_t *)(h + 1), *end = (const uint8_t *)h + h->rtm_msglen;
    Prefix key = {0};
    unsigned offset = 0, width = 0;
    for (int i = 0; i <= RTAX_NETMASK; i++) {
        if (!(h->rtm_addrs & (1 << i))) continue;
        if (p >= end) return nil;
        unsigned n = *p, stride = n ? (n + 3) & ~3u : 4;
        if (stride > (size_t)(end - p)) return nil;
        if (i == RTAX_DST) {
            if (n < 2 || (p[1] != AF_INET && p[1] != AF_INET6)) return nil;
            key.family = p[1];
            offset = key.family == AF_INET ? offsetof(struct sockaddr_in, sin_addr)
                                           : offsetof(struct sockaddr_in6, sin6_addr);
            width = key.family == AF_INET ? 4 : 16;
            if (n < offset + width) return nil;
            memcpy(key.ip, p + offset, width);
            if (h->rtm_flags & RTF_HOST) {
                key.bits = width * 8;
                return routeKey(key);
            }
        } else if (i == RTAX_NETMASK && width) {
            for (unsigned j = 0; j < width && offset + j < n; j++) {
                uint8_t b = p[offset+j];
                key.bits += __builtin_popcount(b);
                if (b != maskByte(key.bits - (int)j * 8)) return nil;
            }
            return routeKey(key);
        }
        p += stride;
    }
    return nil;
}

static NSDictionary<NSData *, NSNumber *> *routeTable(void) {
    int mib[] = {CTL_NET, PF_ROUTE, 0, AF_UNSPEC, NET_RT_DUMP, 0};
    for (int attempt = 0; attempt < 3; attempt++) {
        size_t size = 0;
        if (sysctl(mib, 6, NULL, &size, NULL, 0)) return nil;
        size += 4096;
        NSMutableData *buffer = [NSMutableData dataWithLength:size];
        if (sysctl(mib, 6, buffer.mutableBytes, &size, NULL, 0)) {
            if (errno == ENOMEM) continue;
            return nil;
        }
        NSMutableDictionary *table = [NSMutableDictionary dictionary];
        const uint8_t *bytes = buffer.bytes;
        while (size >= sizeof(struct rt_msghdr)) {
            const struct rt_msghdr *h = (const struct rt_msghdr *)bytes;
            if (h->rtm_msglen < sizeof(*h) || h->rtm_msglen > size) {
                errno = EINVAL;
                return nil;
            }
            if (h->rtm_version == RTM_VERSION && !(h->rtm_flags & (RTF_IFSCOPE | RTF_LLINFO | RTF_WASCLONED))) {
                NSData *key = destination(h);
                if (key && [routes containsObject:key]) table[key] = @(h->rtm_index);
            }
            bytes += h->rtm_msglen;
            size -= h->rtm_msglen;
        }
        return table;
    }
    return nil;
}

typedef struct {
    struct rt_msghdr header;
    uint8_t payload[2 * sizeof(struct sockaddr_in6) + sizeof(struct sockaddr_dl)];
} RouteMessage;

static void makeMessage(RouteMessage *msg, Prefix p, unsigned index, BOOL add) {
    memset(msg, 0, sizeof(*msg));
    struct rt_msghdr *h = &msg->header;
    h->rtm_version = RTM_VERSION;
    h->rtm_type = add ? RTM_ADD : RTM_DELETE;
    h->rtm_flags = RTF_UP | RTF_STATIC;
    h->rtm_addrs = RTA_DST | RTA_GATEWAY;
    h->rtm_index = index;
    h->rtm_pid = getpid();
    size_t n = address(msg->payload, p, NO);
    struct sockaddr_dl link = {.sdl_len = sizeof(link), .sdl_family = AF_LINK, .sdl_index = index};
    memcpy(msg->payload + n, &link, sizeof(link));
    n += sizeof(link);
    if (p.bits == (p.family == AF_INET ? 32 : 128)) h->rtm_flags |= RTF_HOST;
    else {
        h->rtm_addrs |= RTA_NETMASK;
        n += address(msg->payload + n, p, YES);
    }
    h->rtm_msglen = sizeof(*h) + n;
}

static NSMutableSet<NSData *> *installed;

static NSDictionary *syncRoutes(BOOL add) {
    if (!routes.count || (!add && !installed.count)) return @{@"ok":@YES};
    NSDictionary *table = routeTable();
    if (!table) return systemError(@"读取路由表失败");
    int fd = socket(PF_ROUTE, SOCK_RAW, AF_UNSPEC);
    if (fd < 0) return systemError(@"打开路由套接字失败");
    int loop = 0;
    setsockopt(fd, SOL_SOCKET, SO_USELOOPBACK, &loop, sizeof(loop));
    NSDictionary *error = nil;
    int seq = 0;
    for (NSData *key in routes) {
        NSNumber *owner = table[key];
        if (add && owner) {
            if (owner.unsignedIntValue == deviceIndex) continue;
            error = failure(@"目标路由已由其他网络接口接管");
            break;
        }
        if (!add && (![installed containsObject:key] || owner.unsignedIntValue != deviceIndex)) continue;
        RouteMessage msg;
        Prefix p;
        [key getBytes:&p length:sizeof(p)];
        makeMessage(&msg, p, deviceIndex, add);
        msg.header.rtm_seq = ++seq;
        if (write(fd, &msg, msg.header.rtm_msglen) != msg.header.rtm_msglen) {
            if (!add && errno == ESRCH) continue;
            error = systemError(add ? @"添加虚拟网卡路由失败" : @"清理虚拟网卡路由失败");
            if (add) break;
        } else if (add) [installed addObject:key];
    }
    close(fd);
    // A successful write is insufficient if another network provider has
    // changed the table concurrently. Verify ownership before publishing DNS.
    if (add && !error && seq) {
        NSDictionary *current = routeTable();
        if (!current) return systemError(@"核对虚拟网卡路由失败");
        for (NSData *key in routes) {
            if ([current[key] unsignedIntValue] != deviceIndex)
                return failure(@"虚拟网卡路由尚未生效或已被其他网络接口替换");
        }
    }
    return error ?: @{@"ok":@YES};
}

static NSDictionary *resolver(NSArray *dns) {
    return @{@"ServerAddresses":dns, @"SupplementalMatchDomains":@[@""], @"SupplementalMatchOrders":@[@1]};
}

static NSDictionary *syncDNS(void) {
    if (!servers.count) return @{@"ok":@YES};
    NSDictionary *value = resolver(servers);
    if (dnsStore) {
        id existing = CFBridgingRelease(SCDynamicStoreCopyValue(dnsStore, (__bridge CFStringRef)dnsKey));
        if ([existing isEqual:value]) return @{@"ok":@YES};
        CFRelease(dnsStore);
        dnsStore = NULL;
    }
    dnsStore = SCDynamicStoreCreate(NULL, CFSTR("Clash Club TUN"), NULL, NULL);
    dnsKey = [NSString stringWithFormat:@"State:/Network/Service/clash-club-%@/DNS", NSUUID.UUID.UUIDString];
    if (!dnsStore || !SCDynamicStoreAddTemporaryValue(dnsStore, (__bridge CFStringRef)dnsKey,
                                                     (__bridge CFDictionaryRef)value))
        return failure(@"无法注册虚拟网卡 DNS");
    return @{@"ok":@YES};
}

NSDictionary *ClubTunOpen(NSDictionary *request, int *outFD) {
    *outFD = -1;
    if (deviceFD >= 0) return failure(@"虚拟网卡正在使用");
    NSSet *plan = validate(request);
    uint32_t unit;
    if (!plan || !requestedUnit(request[@"device"], &unit)) return failure(@"虚拟网卡参数无效");
    char name[IFNAMSIZ] = {0};
    int fd = openDevice(name, unit);
    if (fd < 0) return systemError(@"创建虚拟网卡失败");
    unsigned index = if_nametoindex(name);
    if (!index || index > UINT16_MAX || !configure(name, request) ||
        (*outFD = fcntl(fd, F_DUPFD_CLOEXEC, 0)) < 0) {
        NSDictionary *error = systemError(@"配置虚拟网卡失败");
        close(fd);
        return error;
    }
    deviceFD = fd;
    deviceName = @(name);
    deviceIndex = index;
    routes = plan;
    installed = [NSMutableSet set];
    servers = [request[@"dns"] copy];
    return @{@"ok":@YES, @"device":deviceName};
}

NSDictionary *ClubTunReconcile(void) {
    if (!active) return @{@"ok":@YES};
    if (if_nametoindex(deviceName.UTF8String) != deviceIndex) return failure(@"虚拟网卡已失效");
    NSDictionary *result = syncRoutes(YES);
    return result[@"error"] ? result : syncDNS();
}

NSDictionary *ClubTunActivate(void) {
    if (deviceFD < 0) return failure(@"尚未创建虚拟网卡");
    active = YES;
    NSDictionary *result = ClubTunReconcile();
    if (result[@"error"]) ClubTunClose();
    return result;
}

NSDictionary *ClubTunClose(void) {
    active = NO;
    if (dnsStore) CFRelease(dnsStore);
    dnsStore = NULL;
    dnsKey = nil;
    NSDictionary *result = @{@"ok":@YES};
    if (deviceFD >= 0) {
        if (if_nametoindex(deviceName.UTF8String) == deviceIndex) result = syncRoutes(NO);
        close(deviceFD);
    }
    deviceFD = -1;
    deviceName = nil;
    deviceIndex = 0;
    routes = installed = nil;
    servers = nil;
    return result;
}

// No persistent routes or DNS edits. configd drops the temporary DNS entry
// on disconnect; the kernel destroys utun when both FD owners disconnect.
NSDictionary *ClubTunRecover(void) {
    return ClubTunClose();
}
