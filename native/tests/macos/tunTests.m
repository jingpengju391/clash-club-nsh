// clang -fobjc-arc -Wall -Wextra -Werror -framework Foundation -framework SystemConfiguration native/tests/macos/tunTests.m -o /tmp/club-tun-tests
#import <Foundation/Foundation.h>
#import <SystemConfiguration/SystemConfiguration.h>
#include <assert.h>
#include <sys/sysctl.h>
#include <sys/socket.h>
#include <sys/ioctl.h>
#include <unistd.h>
#include <net/if.h>
#include <fcntl.h>

static NSMutableData *table;
static int adds, deletes, failAt, sockets, lostAt;
static int mockWrite(const void *bytes, size_t n);
static int mockTable(void *bytes, size_t *n) {
    if (bytes) {
        assert(*n >= table.length);
        [table getBytes:bytes length:table.length];
    }
    *n = table.length;
    return 0;
}

#define socket(d,t,p) (++sockets, 99)
#define sysctl(m,c,o,n,p,l) ((void)(m),mockTable(o,n))
#define ioctl(fd,req,arg) ((void)(fd),(void)(arg),0)
#define fcntl(fd,cmd,...) ((void)(fd),0)
#define setsockopt(fd,l,o,v,n) ((void)(fd),(void)(v),0)
#define write(fd,bytes,n) ((void)(fd),mockWrite(bytes,n))
#define close(fd) ((void)(fd))
#define if_nametoindex(name) ((void)(name),7u)
#define SCDynamicStoreCreate(a,b,c,d) NULL
#define SCDynamicStoreAddTemporaryValue(s,k,v) false
#import "../../macos/network/Tun.m"

static int mockWrite(const void *bytes, size_t n) {
    const struct rt_msghdr *h = bytes;
    assert(n == h->rtm_msglen && h->rtm_index == 7 && destination(h));
    if (h->rtm_type == RTM_ADD) {
        if (++adds == failAt) {
            errno = EIO;
            return -1;
        }
        if (adds != lostAt) [table appendBytes:bytes length:n];
    } else {
        assert(h->rtm_type == RTM_DELETE);
        deletes++;
    }
    return (int)n;
}

static NSDictionary *request(void) {
    return @{@"address":@[@"198.18.0.1/30", @"fdfe:dcba:9876::1/126"], @"mtu":@1500,
             @"routes":@[@"10.128.0.0/9", @"2001:db8::/32"], @"dns":@[@"198.18.0.2", @"fdfe:dcba:9876::2"]};
}

static void prepare(void) {
    deviceFD = 99;
    deviceName = @"utun9";
    deviceIndex = 7;
    routes = validate(request());
    installed = [NSMutableSet set];
    table = [NSMutableData data];
    adds = deletes = failAt = lostAt = 0;
}

int main(void) {
    @autoreleasepool {
        assert(ClubTunActivate()[@"error"]);
        assert(ClubTunReconcile()[@"ok"]);
        assert(ClubTunRecover()[@"ok"]);
        assert(validate(request()).count == 4);
        uint32_t unit = 999;
        assert(requestedUnit(nil, &unit) && unit == 0);
        assert(requestedUnit(@"utun0", &unit) && unit == 1);
        assert(requestedUnit(@"utun1500", &unit) && unit == 1501);
        assert(!requestedUnit(@"utun-1", &unit));
        assert(!requestedUnit(@"utun1500x", &unit));
        assert(!requestedUnit(@"utun65536", &unit));
        assert(!requestedUnit(@"en0", &unit));
        NSDictionary *v4 = @{@"address":@[@"28.0.0.1/30"], @"mtu":@1500,
                             @"routes":@[], @"dns":@[@"28.0.0.2"]};
        assert(validate(v4).count == 1);
        NSMutableDictionary *manual = v4.mutableCopy;
        manual[@"dns"] = @[];
        assert(validate(manual).count == 1);
        assert([resolver(request()[@"dns"])[@"ServerAddresses"] isEqual:request()[@"dns"]]);
        for (NSDictionary *bad in @[
            @{@"device":@"utun"}, @{@"device":@42}, @{@"address":@[]}, @{@"address":@[@"127.0.0.1/30"]}, @{@"address":@[@"198.18.0.1/8"]},
            @{@"address":@[@"fe80::1/126"]}, @{@"mtu":@1}, @{@"mtu":@65536}, @{@"mtu":@1500.1},
            @{@"routes":@[@"1.2.3.4/33"]}, @{@"routes":@[@"10.0.0.0/8x"]}, @{@"routes":@[@42]},
            @{@"routes":@[@"::1/129"]}, @{@"dns":@[@"8.8.8.8"]}, @{@"dns":@[@"198.18.0.2", @"198.18.0.2"]}
        ]) {
            NSMutableDictionary *r = request().mutableCopy;
            [r addEntriesFromDictionary:bad];
            int fd = 9;
            assert(ClubTunOpen(r, &fd)[@"error"] && fd == -1 && !sockets);
        }
        NSMutableDictionary *r = request().mutableCopy;
        r[@"routes"] = @[@"0.0.0.0/0", @"::/0", @"128.0.0.0/1"];
        assert(validate(r).count == 6);
        for (NSString *s in @[@"10.128.0.0/9", @"10.3.8.1/32", @"2001:db8::/34", @"2001:db8::4/128"]) {
            Prefix p;
            assert(parse(s, &p));
            RouteMessage msg;
            makeMessage(&msg, p, 7, YES);
            assert([destination(&msg.header) isEqual:routeKey(p)]);
            msg.header.rtm_msglen = sizeof(msg.header) + 1;
            assert(!destination(&msg.header));
        }
        prepare();
        assert(ClubTunActivate()[@"ok"] && adds == 4);
        assert(ClubTunReconcile()[@"ok"] && adds == 4);
        [table setLength:0];
        assert(ClubTunReconcile()[@"ok"] && adds == 8);
        ((struct rt_msghdr *)table.mutableBytes)->rtm_index = 12;
        assert(ClubTunReconcile()[@"error"]);
        assert(ClubTunClose()[@"ok"] && deletes == 3);
        assert(ClubTunClose()[@"ok"] && deletes == 3);
        prepare();
        failAt = 3;
        assert(ClubTunActivate()[@"error"] && deletes == 2 && deviceFD == -1);
        prepare();
        lostAt = 2;
        assert(ClubTunActivate()[@"error"] && deletes == 3 && deviceFD == -1);
        prepare();
        servers = request()[@"dns"];
        assert(ClubTunActivate()[@"error"] && deletes == 4 && deviceFD == -1);
        puts("TUN plan validation, route messages, repair, ownership and rollback passed");
    }
}
