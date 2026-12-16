// Only the approved, hardened NSH build may launch its own private Smart copy.
// Smart itself never has a setuid bit. In particular, callers cannot supply an
// executable, extra Mihomo options, or an environment for the privileged core.
#include <Security/Security.h>
#include <arpa/inet.h>
#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

extern int system_proxy(int argc, char **argv);

static int parent_hash(char hash[41]) {
    pid_t pid = getppid();
    if (pid <= 1) return 0;
    CFNumberRef number = CFNumberCreate(NULL, kCFNumberIntType, &pid);
    const void *key = kSecGuestAttributePid, *value = number;
    CFDictionaryRef attributes = CFDictionaryCreate(NULL, &key, &value, 1,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    SecCodeRef parent = NULL;
    CFDictionaryRef info = NULL;
    int flags = 0;
    if (SecCodeCopyGuestWithAttributes(NULL, attributes, 0, &parent) ||
        SecCodeCheckValidity(parent, 0, NULL) ||
        SecCodeCopySigningInformation(parent, 0, &info)) return 0;
    CFNumberRef options = CFDictionaryGetValue(info, kSecCodeInfoFlags);
    CFDataRef digest = CFDictionaryGetValue(info, kSecCodeInfoUnique);
    if (!options || !CFNumberGetValue(options, kCFNumberIntType, &flags) ||
        !(flags & kSecCodeSignatureRuntime) || !digest || CFDataGetLength(digest) != 20)
        return 0;
    const UInt8 *bytes = CFDataGetBytePtr(digest);
    for (int i = 0; i < 20; i++) snprintf(hash + i * 2, 3, "%02x", bytes[i]);
    return getppid() == pid;
}

// Darwin may reserve a closed privileged listener against the GUI's uid.
// Test the same bind as Smart, without accepting connections or passing an fd.
static int check_tcp(const char *scope, const char *number) {
    if (strcmp(scope, "local") && strcmp(scope, "any")) return 1;
    if (!*number || strlen(number) > 5 || strspn(number, "0123456789") != strlen(number)) return 1;
    unsigned long port = strtoul(number, NULL, 10);
    if (!port || port > 65535) return 1;
    struct sockaddr_in addr = {
        .sin_len = sizeof(addr), .sin_family = AF_INET, .sin_port = htons(port),
        .sin_addr.s_addr = htonl(!strcmp(scope, "local") ? INADDR_LOOPBACK : INADDR_ANY),
    };
    int fd = socket(AF_INET, SOCK_STREAM, 0), reuse = 1;
    if (fd == -1) return 1;
    int status = 1;
    if (setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &reuse, sizeof(reuse)) == 0) {
        if (bind(fd, (struct sockaddr *)&addr, sizeof(addr)) == 0) status = 0;
        else if (errno == EADDRINUSE) status = 2;
    }
    close(fd);
    return status;
}

int main(int argc, char **argv) {
    char hash[41], smart[PATH_MAX];
    if (!getuid() || !parent_hash(hash)) return 1;
    if (argc == 1 && geteuid() == getuid()) {
        puts(hash);
        return 0;
    }
    if (geteuid() != 0) return 1;
    snprintf(smart, sizeof(smart),
        "/Library/PrivilegedHelperTools/org.mihomo-party.clash-party.native.tun.%u/%s/mihomo-smart",
        getuid(), hash);
    if (argc >= 2 && !strcmp(argv[1], "--system-proxy") && access(smart, X_OK) == 0)
        return system_proxy(argc, argv);
    if (argc == 4 && !strcmp(argv[1], "--check-tcp") && access(smart, X_OK) == 0)
        return check_tcp(argv[2], argv[3]);
    if (argc != 5 || strcmp(argv[1], "-d") || argv[2][0] != '/' ||
        strcmp(argv[3], "-ext-ctl-unix") || argv[4][0] != '/') return 1;
    char *args[] = {smart, "-d", argv[2], "-ext-ctl-unix", argv[4], NULL};
    char *env[] = {"PATH=/usr/bin:/bin:/usr/sbin:/sbin", NULL};
    execve(smart, args, env);
    return 1;
}
