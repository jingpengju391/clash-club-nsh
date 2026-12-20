#import <Foundation/Foundation.h>

// Serial service queue only. The caller owns outFD. Install routes only after
// Concord has adopted the device and bound outbound sockets to the physical link.
NSDictionary *ClubTunOpen(NSDictionary *request, int *outFD);
NSDictionary *ClubTunActivate(void);
NSDictionary *ClubTunClose(void);
NSDictionary *ClubTunReconcile(void);
NSDictionary *ClubTunRecover(void);
