#import "Network.h"
#import "Proxy.h"
#import <ServiceManagement/ServiceManagement.h>
#include <unistd.h>

// 0 ready, 1 needs approval, 2 missing/unsigned, 3 registration failed.
int ClubNetworkStatus(bool install, bool interactive) {
    @autoreleasepool {
        // A CLI, unsigned development executable or integration fixture must
        // never borrow the installed GUI's registration or request approval.
        if (![NSBundle.mainBundle.bundleIdentifier isEqual:@"org.clash.club"]) return 2;
        if (@available(macOS 13.0, *)) {
            SMAppService *service = [SMAppService daemonServiceWithPlistName:CLUB_PLIST];
            SMAppServiceStatus status = service.status;
            if (install && status == SMAppServiceStatusNotRegistered) {
                if (!ClubRequirement(@CLUB_NETWORK)) return 2;
                NSError *error = nil;
                [service registerAndReturnError:&error];
                status = service.status;
                if (error && status == SMAppServiceStatusNotRegistered) return 3;
            }
            if (status == SMAppServiceStatusEnabled) return 0;
            if (status == SMAppServiceStatusRequiresApproval) {
                if (interactive) dispatch_async(dispatch_get_main_queue(), ^{
                    [SMAppService openSystemSettingsLoginItems];
                });
                return 1;
            }
            return 2;
        }
        return access("/Library/LaunchDaemons/" CLUB_NETWORK ".plist", F_OK) ? 2 : 0;
    }
}

char *ClubProxyRead(void) {
    @autoreleasepool {
        NSData *data = [NSJSONSerialization dataWithJSONObject:ClubProxyCurrent() options:0 error:NULL];
        return data ? strndup(data.bytes, data.length) : NULL;
    }
}
