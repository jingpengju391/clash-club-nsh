#pragma once
#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <xpc/xpc.h>

#define CLUB_NETWORK "org.clash.club.network"
#define CLUB_PLIST @CLUB_NETWORK ".plist"

// Require the same Apple signing team even when a different app registers
// the same Mach service name. Ad-hoc builds cannot control system settings.
static inline NSString *ClubRequirement(NSString *identifier) {
    SecCodeRef code = NULL;
    CFDictionaryRef info = NULL;
    if (SecCodeCopySelf(kSecCSDefaultFlags, &code)) return nil;
    OSStatus status = SecCodeCopySigningInformation(code, kSecCSSigningInformation, &info);
    CFRelease(code);
    if (status) return nil;
    NSString *team = CFBridgingRelease(info)[(__bridge NSString *)kSecCodeInfoTeamIdentifier];
    if (!team.length || [team rangeOfCharacterFromSet:
        NSCharacterSet.alphanumericCharacterSet.invertedSet].location != NSNotFound) return nil;
    return [NSString stringWithFormat:@"anchor apple generic and identifier \"%@\" and certificate leaf[subject.OU] = \"%@\"", identifier, team];
}

bool ClubNetworkPathChanged(void);
bool ClubNetworkLinkChanged(void);
char *ClubPrimaryInterface(void);
char *ClubNetworkRequest(const char *json, int *outFD);
void ClubNetworkSetDisconnectHandler(void (*handler)(void));
