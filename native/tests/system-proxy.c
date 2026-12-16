// Isolated gate test: only CoreFoundation dictionaries, no system preference access.
#include <SystemConfiguration/SystemConfiguration.h>
#include <assert.h>

static CFMutableArrayRef mock_services;
static int sets, commits, applies, restores, failures, locks, unlocks;
static bool busy, commit_error, edit_error;
static bool set_config(SCNetworkProtocolRef proto, CFDictionaryRef next) {
    if (edit_error) return false;
    sets++;
    CFDictionarySetValue((CFMutableDictionaryRef)proto, CFSTR("proxies"), next);
    return true;
}
static bool apply(void) {
    applies++;
    if (failures == 0) return true;
    failures--;
    return false;
}
#define SCPreferencesCreate(a,b,c) ((SCPreferencesRef)CFRetain(CFSTR("mock")))
#define SCPreferencesLock(p,w) (++locks, !busy)
#define SCPreferencesUnlock(p) (++unlocks)
#define SCPreferencesGetValue(p,k) ((CFPropertyListRef)mock_services)
#define SCPreferencesSetValue(p,k,v) (++restores, CFArrayGetCount(v) == CFArrayGetCount(mock_services))
#define SCNetworkSetCopyCurrent(p) ((SCNetworkSetRef)CFRetain(CFSTR("set")))
#define SCNetworkSetCopyServices(s) ((CFArrayRef)CFRetain(mock_services))
#define SCNetworkServiceGetEnabled(s) (!CFDictionaryContainsKey((CFDictionaryRef)s,CFSTR("disabled")))
#define SCNetworkServiceCopyProtocol(s,k) ((SCNetworkProtocolRef)CFRetain(s))
#define SCNetworkProtocolGetConfiguration(p) ((CFDictionaryRef)CFDictionaryGetValue((CFDictionaryRef)p,CFSTR("proxies")))
#define SCNetworkProtocolGetEnabled(p) (!CFDictionaryContainsKey((CFDictionaryRef)p,CFSTR("inactive")))
#define SCNetworkProtocolSetConfiguration(p,d) set_config(p,d)
#define SCPreferencesCommitChanges(p) ((void)(p), ++commits, !commit_error)
#define SCPreferencesApplyChanges(p) apply()
#define SCError() kSCStatusPrefsBusy
#include "../macos/system-proxy.c"

static CFMutableDictionaryRef service(void) {
    CFMutableDictionaryRef d = CFDictionaryCreateMutable(NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFArrayAppendValue(mock_services,d);
    CFRelease(d);
    return d;
}
static CFMutableDictionaryRef config(CFIndex i) {
    return (CFMutableDictionaryRef)SCNetworkProtocolGetConfiguration(CFArrayGetValueAtIndex(mock_services,i));
}

int main(void) {
    char *on[] = {"gate","--system-proxy","on","7890","localhost","*.local","<local>","10.0.0.0/8","::1"};
    char *off[] = {"gate","--system-proxy","off","7890"};
    char *bad[] = {"gate","--system-proxy","on","7890","not valid"};
    assert(system_proxy(5,bad) == ProxyInvalid);
    assert(system_proxy(4,on) == ProxyInvalid);
    assert(system_proxy(5,off) == ProxyInvalid);
    for (int i=0;i<4;i++) {
        off[3] = (char *[]) {"-7", "0", "65536", "1/2"}[i];
        assert(system_proxy(4,off) == ProxyInvalid);
    }
    off[3] = "7890";
    assert(!locks);
    mock_services = CFArrayCreateMutable(NULL,0,&kCFTypeArrayCallBacks);
    for (int i=0;i<13;i++) service();
    CFDictionarySetValue(service(),CFSTR("disabled"),kCFBooleanTrue);
    CFDictionarySetValue(service(),CFSTR("inactive"),kCFBooleanTrue);
    busy = true;
    assert(system_proxy(9,on) == ProxyBusy && !sets && !unlocks);
    busy = false;
    assert(system_proxy(9,on) == ProxyOK && sets == 13 && commits == 1 && applies == 1);
    for (int i=0;i<13;i++) {
        assert(eligible(config(i),7890,false));
        assert(!eligible(config(i),7891,false));
        assert(CFArrayGetCount(CFDictionaryGetValue(config(i),kSCPropNetProxiesExceptionsList)) == 5);
    }
    assert(!config(13) && !config(14));
    assert(system_proxy(9,on) == ProxyOK && sets == 13 && commits == 1 && applies == 1);
    CFDictionarySetValue(config(0), kSCPropNetProxiesProxyAutoConfigEnable,kCFBooleanTrue);
    CFDictionarySetValue(config(1), kSCPropNetProxiesHTTPProxy,CFSTR("example.org"));
    CFDictionarySetValue(config(2), CFSTR("SOCKSUser"),CFSTR("example"));
    CFDictionarySetValue(config(3), kSCPropNetProxiesHTTPSEnable,kCFBooleanFalse);
    CFDictionarySetValue(config(4), kSCPropNetProxiesSOCKSPort,kCFBooleanTrue);
    CFDictionarySetValue(config(5), kSCPropNetProxiesProxyAutoDiscoveryEnable,kCFBooleanTrue);
    CFDictionarySetValue(config(6), kSCPropNetProxiesExcludeSimpleHostnames,kCFBooleanTrue);
    assert(system_proxy(4,off) == ProxyOK && sets == 20 && commits == 2 && applies == 2);
    for (int i=0;i<13;i++) assert(number(config(i),kSCPropNetProxiesHTTPEnable) == (i<6));
    assert(number(config(6), kSCPropNetProxiesExcludeSimpleHostnames) == 1);
    assert(CFArrayGetCount(CFDictionaryGetValue(config(6),kSCPropNetProxiesExceptionsList)) == 5);
    edit_error = true;
    assert(system_proxy(9,on) == ProxyError && commits == 2 && applies == 2);
    edit_error = false; commit_error = true;
    assert(system_proxy(9,on) == ProxyError && commits == 3 && applies == 2);
    commit_error = false; failures = 1;
    assert(system_proxy(4,off) == ProxyError && restores == 1 && commits == 5 && applies == 4);
    failures = 2;
    assert(system_proxy(9,on) == ProxyApplyError && restores == 2 && commits == 7 && applies == 6);
    assert(locks == unlocks+1);
    CFRelease(mock_services);
}
