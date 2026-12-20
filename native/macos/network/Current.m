#import "Proxy.h"
#import <SystemConfiguration/SystemConfiguration.h>

static NSDictionary *effectiveProxy(NSDictionary *d) {
    NSDictionary *other = @{@"op":@"other"};
    if (!d || [d[@"ProxyAutoDiscoveryEnable"] boolValue]) return other;
    NSNumber *port = nil;
    int count = 0;
    for (NSString *scheme in @[@"HTTP", @"HTTPS", @"SOCKS"]) {
        if (![d[[scheme stringByAppendingString:@"Enable"]] boolValue]) continue;
        if (![d[[scheme stringByAppendingString:@"Proxy"]] isEqual:@"127.0.0.1"]) return other;
        NSNumber *p = d[[scheme stringByAppendingString:@"Port"]];
        if (![p isKindOfClass:NSNumber.class] || p.integerValue < 1 || p.integerValue > 65535 ||
            (port && ![p isEqual:port])) return other;
        port = p;
        ++count;
    }
    if ([d[@"ProxyAutoConfigEnable"] boolValue]) {
        NSString *url = d[@"ProxyAutoConfigURLString"];
        if (count || ![url isKindOfClass:NSString.class] || d[@"ProxyAutoConfigJavaScript"]) return other;
        NSNumber *pacPort = [NSURLComponents componentsWithString:url].port;
        if (pacPort.integerValue < 1 || pacPort.integerValue > 65535 ||
            ![url isEqual:[NSString stringWithFormat:@"http://127.0.0.1:%@/pac",pacPort]]) return other;
        return @{@"op":@"pac", @"url":url};
    }
    if (!count) return @{@"op":@"off"};
    return count == 3 ? @{@"op":@"manual", @"port":port} : other;
}

NSDictionary *ClubProxyCurrent(void) {
    return effectiveProxy(CFBridgingRelease(SCDynamicStoreCopyProxies(NULL)));
}
