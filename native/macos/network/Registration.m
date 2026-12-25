#import "Network.h"
#import "Proxy.h"
#import <ServiceManagement/ServiceManagement.h>
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#include <unistd.h>
#include <spawn.h>
#include <sys/wait.h>
#include <errno.h>

extern char **environ;

static dispatch_semaphore_t launchReady;
static bool launchedAtLogin;

void ClubObserveLogin(void) {
    launchReady = dispatch_semaphore_create(0);
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidFinishLaunchingNotification
        object:nil queue:nil usingBlock:^(__unused NSNotification *note) {
            NSAppleEventDescriptor *event = NSAppleEventManager.sharedAppleEventManager.currentAppleEvent;
            launchedAtLogin = event.eventID == kAEOpenApplication &&
                [event paramDescriptorForKeyword:keyAEPropData].enumCodeValue == keyAELaunchedAsLogInItem;
            dispatch_semaphore_signal(launchReady);
        }];
}

bool ClubLaunchedAtLogin(void) {
    if (!launchReady || dispatch_semaphore_wait(launchReady, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC))) return false;
    return launchedAtLogin;
}

// 0 ready, 1 needs approval, 2 missing/unsigned, 3 registration failed,
// 4 service metadata is not available to SMAppService.
static BOOL ClubLegacyServiceAvailable(void) {
    if (access("/Library/PrivilegedHelperTools/" CLUB_NETWORK, X_OK) ||
        access("/Library/LaunchDaemons/" CLUB_NETWORK ".plist", F_OK)) return NO;
    pid_t pid = 0;
    char *const args[] = {"/bin/launchctl", "print", "system/" CLUB_NETWORK, NULL};
    if (posix_spawn(&pid, args[0], NULL, NULL, args, environ)) return NO;
    int status = 0;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {}
    return WIFEXITED(status) && WEXITSTATUS(status) == 0;
}

int ClubNetworkStatus(bool install, bool interactive) {
    @autoreleasepool {
        // A CLI, unsigned development executable or integration fixture must
        // never borrow the installed GUI's registration or request approval.
        if (![NSBundle.mainBundle.bundleIdentifier isEqual:@"org.clash.club"]) return 2;
        // Signed packages built for local testing use the same single network
        // daemon, installed by the PKG. It avoids the notarization requirement
        // imposed on app-contained LaunchDaemons by SMAppService.
        if (ClubLegacyServiceAvailable()) return 0;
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
            if (status == SMAppServiceStatusNotFound) return 4;
            return 2;
        }
        return 2;
    }
}

char *ClubProxyRead(void) {
    @autoreleasepool {
        NSData *data = [NSJSONSerialization dataWithJSONObject:ClubProxyCurrent() options:0 error:NULL];
        return data ? strndup(data.bytes, data.length) : NULL;
    }
}
