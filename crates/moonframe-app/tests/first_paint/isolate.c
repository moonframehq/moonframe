// Restrict all app children before exec. The only TCP destination port is the
// ephemeral one chosen for this run. Block IP datagrams including DNS.
#define _GNU_SOURCE
#include <err.h>
#include <fcntl.h>
#include <linux/landlock.h>
#include <seccomp.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

static const unsigned long reads = LANDLOCK_ACCESS_FS_EXECUTE | LANDLOCK_ACCESS_FS_READ_FILE | LANDLOCK_ACCESS_FS_READ_DIR;
static const unsigned long access_mask = (LANDLOCK_ACCESS_FS_TRUNCATE << 1) - 1;
static void allow(int rules, const char *name, unsigned long mask) {
    int fd = open(name, O_PATH | O_CLOEXEC);
    if (fd < 0) err(2, "open %s", name);
    struct stat st;
    if (fstat(fd, &st)) err(2,"fstat");
    if (!S_ISDIR(st.st_mode)) mask &= reads & ~LANDLOCK_ACCESS_FS_READ_DIR;
    struct landlock_path_beneath_attr path = {.parent_fd=fd, .allowed_access=mask};
    if (syscall(SYS_landlock_add_rule, rules, LANDLOCK_RULE_PATH_BENEATH, &path, 0)) err(2, "add %s", name);
    close(fd);
}

int main(int argc, char **argv) {
    if (argc < 7) errx(2, "usage: isolate HOME PROFILE_SOURCE BIN_DIR HELPER PORT PROGRAM [ARGS]");
    struct landlock_ruleset_attr attr = {
        .handled_access_fs=access_mask,
        .handled_access_net=LANDLOCK_ACCESS_NET_CONNECT_TCP,
    };
    int fd = syscall(SYS_landlock_create_ruleset, &attr, sizeof(attr), 0);
    if (fd < 0) err(2, "Landlock (ABI 4 required)");
    allow(fd,argv[1],access_mask);
    allow(fd,argv[2],reads);
    allow(fd,argv[3],reads);
    allow(fd,argv[4],reads);
    const char *libs[] = {"/usr","/bin","/lib","/lib64","/sys","/proc","/etc","/var/cache/fontconfig",NULL};
    for(int i=0;libs[i];i++) if(access(libs[i],F_OK)==0) allow(fd,libs[i],reads);
    allow(fd,"/dev",reads|LANDLOCK_ACCESS_FS_WRITE_FILE);
    struct landlock_net_port_attr net = {.allowed_access=LANDLOCK_ACCESS_NET_CONNECT_TCP, .port=atoi(argv[5])};
    if(syscall(SYS_landlock_add_rule,fd,LANDLOCK_RULE_NET_PORT,&net,0)) err(2,"port");
    if(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0) || syscall(SYS_landlock_restrict_self,fd,0)) err(2,"sandbox");
    close(fd);
    scmp_filter_ctx filter = seccomp_init(SCMP_ACT_ALLOW);
    if (!filter) errx(2, "seccomp");
    int domains[] = {AF_INET,AF_INET6};
    for (int i=0;i<2;i++) if(seccomp_rule_add(filter, SCMP_ACT_ERRNO(13), SCMP_SYS(socket), 2,
        SCMP_A0(SCMP_CMP_EQ,domains[i]),SCMP_A1(SCMP_CMP_MASKED_EQ,15,SOCK_DGRAM))<0) errx(2,"datagrams");
    if(seccomp_load(filter)<0) errx(2,"load filter");
    seccomp_release(filter);
    execv(argv[6], argv+6);
    err(2, "exec %s",argv[6]);
}
