#import <Foundation/Foundation.h>

// Run on the network service's serial queue. Recover before accepting clients.
NSDictionary *ClubProxyApply(NSDictionary *request);
NSDictionary *ClubProxyRecover(void);
NSDictionary *ClubProxyReconcile(void);

// Read from the effective dynamic store without privileged access.
NSDictionary *ClubProxyCurrent(void);
