// Called only after smart-tun verifies the signed parent and its approved Smart.
// Never accept a remote address, a PAC URL, a service name or a preferences path.
#include <SystemConfiguration/SystemConfiguration.h>
#include <stdlib.h>
#include <string.h>

enum { ProxyOK = 0, ProxyError = 1, ProxyInvalid = 2, ProxyBusy = 3, ProxyApplyError = 4 };

static int number(CFDictionaryRef config, CFStringRef key) {
    CFTypeRef value = CFDictionaryGetValue(config, key);
    int n = 0;
    if (!value) return 0;
    if (CFGetTypeID(value) == CFBooleanGetTypeID()) return CFBooleanGetValue(value);
    if (CFGetTypeID(value) != CFNumberGetTypeID() ||
        !CFNumberGetValue(value, kCFNumberIntType, &n)) return -1;
    return n;
}

// Only replace inactive proxies or an existing NSH-shaped local setting. A
// different network service may have its own PAC, work proxy or credentials.
static bool eligible(CFDictionaryRef config, int port, bool enable) {
    if (!config) return enable;
    if (number(config, kSCPropNetProxiesProxyAutoConfigEnable) ||
        number(config, kSCPropNetProxiesProxyAutoDiscoveryEnable)) return false;
    const CFStringRef enabled[] = { kSCPropNetProxiesHTTPEnable, kSCPropNetProxiesHTTPSEnable, kSCPropNetProxiesSOCKSEnable };
    const CFStringRef hosts[] = { kSCPropNetProxiesHTTPProxy, kSCPropNetProxiesHTTPSProxy, kSCPropNetProxiesSOCKSProxy };
    const CFStringRef ports[] = { kSCPropNetProxiesHTTPPort, kSCPropNetProxiesHTTPSPort, kSCPropNetProxiesSOCKSPort };
    const CFStringRef users[] = { CFSTR("HTTPUser"), CFSTR("HTTPSUser"), CFSTR("SOCKSUser") };
    int active = 0;
    for (int i = 0; i < 3; ++i) {
        if (CFDictionaryContainsKey(config, users[i])) return false;
        if (!number(config, enabled[i])) continue;
        CFTypeRef host = CFDictionaryGetValue(config, hosts[i]);
        CFTypeRef configured = CFDictionaryGetValue(config, ports[i]);
        if (number(config, enabled[i]) != 1 || !host || CFGetTypeID(host) != CFStringGetTypeID() ||
            !CFEqual(host, CFSTR("127.0.0.1")) || !configured || CFGetTypeID(configured) != CFNumberGetTypeID() ||
            number(config, ports[i]) != port) return false;
        ++active;
    }
    return active == 3 || (enable && active == 0);
}

static CFMutableDictionaryRef edited(CFDictionaryRef config, int port, CFArrayRef bypass) {
    CFMutableDictionaryRef result = config ? CFDictionaryCreateMutableCopy(NULL, 0, config) :
        CFDictionaryCreateMutable(NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    int enable = bypass != NULL;
    CFNumberRef flag = CFNumberCreate(NULL, kCFNumberIntType, &enable);
    CFDictionarySetValue(result, kSCPropNetProxiesHTTPEnable, flag);
    CFDictionarySetValue(result, kSCPropNetProxiesHTTPSEnable, flag);
    CFDictionarySetValue(result, kSCPropNetProxiesSOCKSEnable, flag);
    CFRelease(flag);
    if (enable) {
        CFNumberRef n = CFNumberCreate(NULL, kCFNumberIntType, &port);
        CFDictionarySetValue(result, kSCPropNetProxiesHTTPProxy, CFSTR("127.0.0.1"));
        CFDictionarySetValue(result, kSCPropNetProxiesHTTPSProxy, CFSTR("127.0.0.1"));
        CFDictionarySetValue(result, kSCPropNetProxiesSOCKSProxy, CFSTR("127.0.0.1"));
        CFDictionarySetValue(result, kSCPropNetProxiesHTTPPort, n);
        CFDictionarySetValue(result, kSCPropNetProxiesHTTPSPort, n);
        CFDictionarySetValue(result, kSCPropNetProxiesSOCKSPort, n);
        CFDictionarySetValue(result, kSCPropNetProxiesExceptionsList, bypass);
        CFRelease(n);
    }
    return result;
}

static int update_services(SCPreferencesRef prefs, CFArrayRef services, int port, CFArrayRef bypass) {
    bool changed = false, matched = false;
    for (CFIndex i = 0; i < CFArrayGetCount(services); ++i) {
        SCNetworkServiceRef service = CFArrayGetValueAtIndex(services, i);
        if (!SCNetworkServiceGetEnabled(service)) continue;
        SCNetworkProtocolRef proto = SCNetworkServiceCopyProtocol(service, kSCNetworkProtocolTypeProxies);
        if (!proto) continue;
        CFDictionaryRef config = SCNetworkProtocolGetConfiguration(proto);
        if (SCNetworkProtocolGetEnabled(proto) && eligible(config, port, bypass != NULL)) {
            matched = true;
            CFMutableDictionaryRef next = edited(config, port, bypass);
            bool differs = !config || !CFEqual(config, next);
            bool ok = !differs || SCNetworkProtocolSetConfiguration(proto, next);
            CFRelease(next);
            if (!ok) { CFRelease(proto); return ProxyError; }
            changed |= differs;
        }
        CFRelease(proto);
    }
    if (!matched && bypass) return ProxyError;
    if (!changed) return ProxyOK;
    if (!SCPreferencesCommitChanges(prefs)) return ProxyError;
    return SCPreferencesApplyChanges(prefs) ? ProxyOK : ProxyApplyError;
}

static int apply_proxy(int port, CFArrayRef bypass) {
    SCPreferencesRef prefs = SCPreferencesCreate(NULL, CFSTR("Clash Party Native"), NULL);
    if (!prefs) return ProxyError;
    if (!SCPreferencesLock(prefs, false)) {
        int status = SCError() == kSCStatusPrefsBusy ? ProxyBusy : ProxyError;
        CFRelease(prefs);
        return status;
    }
    // Commit writes to disk before Apply notifies configd. Keep the original
    // services under the same lock so a rejected Apply can be undone exactly.
    CFPropertyListRef current = SCPreferencesGetValue(prefs, kSCPrefNetworkServices);
    CFPropertyListRef original = current ? CFPropertyListCreateDeepCopy(NULL, current, kCFPropertyListImmutable) : NULL;
    SCNetworkSetRef set = original ? SCNetworkSetCopyCurrent(prefs) : NULL;
    CFArrayRef services = set ? SCNetworkSetCopyServices(set) : NULL;
    int status = services ? update_services(prefs, services, port, bypass) : ProxyError;
    if (status == ProxyApplyError && SCPreferencesSetValue(prefs, kSCPrefNetworkServices, original) &&
        SCPreferencesCommitChanges(prefs) && SCPreferencesApplyChanges(prefs)) status = ProxyError;
    if (original) CFRelease(original);
    if (services) CFRelease(services);
    if (set) CFRelease(set);
    SCPreferencesUnlock(prefs);
    CFRelease(prefs);
    return status;
}

int system_proxy(int argc, char **argv) {
    if (argc < 4 || argc > 260) return ProxyInvalid;
    bool enable = !strcmp(argv[2], "on");
    if (enable ? argc == 4 : (argc != 4 || strcmp(argv[2], "off"))) return ProxyInvalid;
    if (!*argv[3] || strlen(argv[3]) > 5 || strspn(argv[3], "0123456789") != strlen(argv[3])) return ProxyInvalid;
    int port = atoi(argv[3]);
    if (port < 1 || port > 65535) return ProxyInvalid;
    if (!enable) return apply_proxy(port, NULL);
    CFMutableArrayRef bypass = CFArrayCreateMutable(NULL, 0, &kCFTypeArrayCallBacks);
    for (int i = 4; i < argc; i++) {
        const char *s = argv[i];
        const char *allowed = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-:*?/[]";
        if (!*s || strlen(s) > 255 || (strcmp(s, "<local>") && strspn(s, allowed) != strlen(s))) {
            CFRelease(bypass);
            return ProxyInvalid;
        }
        CFStringRef value = CFStringCreateWithCString(NULL, s, kCFStringEncodingASCII);
        CFArrayAppendValue(bypass, value);
        CFRelease(value);
    }
    int status = apply_proxy(port, bypass);
    CFRelease(bypass);
    return status;
}
