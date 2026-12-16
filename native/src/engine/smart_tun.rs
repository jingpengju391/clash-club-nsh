//! User-approved macOS administrator access for the packaged Smart core only.
use anyhow::{Context, Result, bail, ensure};
use ring::digest::{Context as Digest, SHA256};
use std::{
    env, fs,
    io::Read,
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process::Output,
};
use tokio::process::Command;

const TOOLS: &str = "/Library/PrivilegedHelperTools";
const SMART: &str = "mihomo-smart";
pub(super) const GATE: &str = "smart-tun";
const SMART_HASH: Option<&str> = option_env!("NSH_SMART_SHA256");
const GATE_HASH: Option<&str> = option_env!("NSH_TUN_GATE_SHA256");

// The system prompt is used only for installation/removal. No shell
// or authorization token is involved in a subsequent launch. Quote each argv
// separately, including paths containing apostrophes, spaces or newlines.
const PROMPT: &str = r#"on run args
    set cmd to "/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -eu -c"
    repeat with p in items 2 thru -1 of args
        set cmd to cmd & " " & quoted form of (contents of p)
    end repeat
    try
        do shell script cmd with prompt (item 1 of args) with administrator privileges
        return "ok"
    on error number -128
        return "cancel"
    end try
end run"#;

// Stage in a root-only directory. Verify the bytes *after* copying from the
// writable .app, before publishing anything. No admin operation writes inside
// the bundle, follows an existing destination symlink, or runs the new files.
const INSTALL: &str = r#"
umask 077
base=$1
target="$base/$2"
if [ ! -e "$base" ]; then mkdir -m 755 "$base"; fi
test ! -L "$base" && test "$(stat -f '%u:%OLp' "$base")" = 0:755 || exit 1
test ! -L "$target"
if [ "$3" = remove ]; then
    rm -rf "$target"
    exit 0
fi
stage=$(mktemp -d "$base/.nsh-tun.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
dir="$stage/new/$3"
mkdir -p "$dir"
cd "$dir"
cat "$4/smart-tun" > smart-tun
cat "$4/mihomo-smart" > mihomo-smart
printf '%s  smart-tun\n%s  mihomo-smart\n' "$5" "$6" | shasum -a 256 -c -
chmod 555 mihomo-smart
chmod 4755 smart-tun
chmod 755 "$stage/new" "$dir"
cd "$base"
if [ -e "$target" ]; then mv "$target" "$stage/old"; fi
if ! mv "$stage/new" "$target"; then
    if [ -d "$stage/old" ]; then mv "$stage/old" "$target"; fi
    exit 1
fi
"#;

fn verify(path: &Path, expected: Option<&str>) -> Result<()> {
    let expected = expected.context("请使用打包的 NSH 应用授权 Smart")?;
    ensure!(path.symlink_metadata()?.is_file(), "内核文件类型异常");
    let mut file = fs::File::open(path)?;
    let mut hash = Digest::new(&SHA256);
    let mut buf = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let actual: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    ensure!(
        actual == expected,
        "内置 Smart 或授权组件已变化，请重新安装 NSH"
    );
    Ok(())
}

// Finder can mark an already signed .app as a bundle. Remove only that one
// flag from the current user's outer directory, never custom icons or tags.
fn clear_finder_bundle_flag(app: &Path) -> std::io::Result<bool> {
    let dir = fs::File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(app)?;
    // SAFETY: getuid has no arguments and cannot fail.
    if dir.metadata()?.uid() != unsafe { libc::getuid() } {
        return Ok(false);
    }
    let attr = c"com.apple.FinderInfo".as_ptr();
    let mut info = [0u8; 32];
    let mut bundle = [0u8; 32];
    bundle[8] = 0x20; // Finder.h: kHasBundle (0x2000, big endian)
    // SAFETY: the descriptor remains open, attr is NUL-terminated, and the
    // destination is writable for exactly the requested number of bytes.
    let len = unsafe {
        libc::fgetxattr(
            dir.as_raw_fd(),
            attr,
            info.as_mut_ptr().cast(),
            info.len(),
            0,
            0,
        )
    };
    if len != info.len() as isize || info != bundle {
        return Ok(false);
    }
    // SAFETY: use the same open directory and static attribute name.
    Ok(unsafe { libc::fremovexattr(dir.as_raw_fd(), attr, 0) } == 0)
}

async fn verify_bundle(app: &Path) -> Result<()> {
    let mut check = Command::new("/usr/bin/codesign");
    check
        .args(["--verify", "--deep", "--strict", "--verbose=2"])
        .arg(app);
    let mut result = check.output().await?;
    let finder_info = |out: &Output| {
        [&out.stdout, &out.stderr]
            .iter()
            .any(|text| String::from_utf8_lossy(text).contains("com.apple.FinderInfo"))
    };
    if !result.status.success()
        && finder_info(&result)
        && clear_finder_bundle_flag(app).unwrap_or(false)
    {
        // A metadata change is never evidence of a valid signature.
        result = check.output().await?;
    }
    if !result.status.success() {
        if finder_info(&result) {
            bail!("访达附加信息影响签名校验，请从原始压缩包重新解压到「应用程序」后再授权");
        }
        bail!("NSH 应用签名校验失败，请重新安装");
    }
    Ok(())
}

fn approved(output: Output) -> Result<bool> {
    match (output.status.success(), output.stdout.as_slice()) {
        (true, b"ok\n") => Ok(true),
        (true, b"cancel\n") => Ok(false),
        _ => bail!("Smart 管理员权限设置失败，请检查管理员权限及磁盘空间"),
    }
}

pub(super) struct SmartTun {
    bundled: PathBuf,
    installed: PathBuf,
}

impl SmartTun {
    pub fn discover(assets: &Path) -> Result<Self> {
        let exe = env::current_exe()?;
        let app = exe.ancestors().nth(3).context("未找到应用包")?;
        ensure!(
            app.extension().is_some_and(|ext| ext == "app")
                && exe == app.join("Contents/MacOS/clash-party-native")
                && assets == app.join("Contents/Resources")
                && env::var_os("CLASH_PARTY_RESOURCES").is_none(),
            "只能在打包的 NSH 中授权内置 Smart，不能授权外部资源"
        );
        let bundled = assets.join("sidecar");
        ensure!(bundled.canonicalize()? == bundled, "内核目录不能是符号链接");
        let gate = bundled.join(GATE);
        verify(&gate, GATE_HASH)?;
        // Read the actual running parent's CDHash, not the one on disk after an update.
        let out = std::process::Command::new(gate).output()?;
        let hash = std::str::from_utf8(&out.stdout)?.trim();
        ensure!(
            out.status.success() && hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "无法验证当前 NSH 签名，请重新打开已安装的应用"
        );
        // SAFETY: getuid takes no parameters and cannot fail.
        let uid = unsafe { libc::getuid() };
        ensure!(uid != 0, "请以普通用户运行 NSH");
        let installed = Path::new(TOOLS)
            .join(format!("org.mihomo-party.clash-party.native.tun.{uid}"))
            .join(hash);
        Ok(Self { bundled, installed })
    }

    pub fn ready(&self) -> bool {
        let protected = |path: &Path, dir: bool, mode| {
            path.symlink_metadata().is_ok_and(|m| {
                m.uid() == 0
                    && m.mode() & 0o7777 == mode
                    && if dir { m.is_dir() } else { m.is_file() }
            })
        };
        self.installed
            .ancestors()
            .take(3)
            .all(|p| protected(p, true, 0o755))
            && protected(&self.installed.join(GATE), false, 0o4755)
            && protected(&self.installed.join(SMART), false, 0o555)
    }

    pub(super) fn proxy_gate(&self) -> Option<PathBuf> {
        self.ready().then(|| self.installed.join(GATE))
    }

    pub fn use_admin(ready: bool, tun: bool) -> Result<bool> {
        ensure!(
            !tun || ready,
            "请先在「内核设置」中授权 Smart 管理员权限，或关闭虚拟网卡"
        );
        Ok(ready)
    }

    pub fn runtime(&self, binary: &Path) -> Result<PathBuf> {
        ensure!(binary == self.bundled.join(SMART), "只能授权内置 Smart");
        ensure!(self.ready(), "请先在「内核设置」中授权 Smart 管理员权限");
        Ok(self.installed.join(GATE))
    }

    pub async fn set(&self, grant: bool) -> Result<bool> {
        let mut cmd = Command::new("/usr/bin/osascript");
        cmd.args(["-e", PROMPT]).arg(if grant {
            "Clash Party NSH 请求为当前用户安装内置 Smart 的管理员启动组件。授权后 Smart 以管理员权限运行，并可批量开关本机手动代理。"
        } else {
            "Clash Party NSH 请求移除当前用户的 Smart 管理员启动组件。"
        });
        cmd.args([INSTALL, "nsh-tun", TOOLS])
            .arg(self.installed.parent().unwrap().file_name().unwrap());
        if grant {
            verify(&self.bundled.join(SMART), SMART_HASH)?;
            verify(&self.bundled.join(GATE), GATE_HASH)?;
            verify_bundle(self.bundled.ancestors().nth(3).unwrap()).await?;
            cmd.arg(self.installed.file_name().unwrap())
                .arg(&self.bundled)
                .arg(GATE_HASH.unwrap())
                .arg(SMART_HASH.unwrap());
        } else {
            cmd.arg("remove");
        }
        if !approved(
            cmd.kill_on_drop(true)
                .output()
                .await
                .context("无法打开 macOS 授权窗口")?,
        )? {
            return Ok(false);
        }
        ensure!(
            self.ready() == grant,
            "Smart 管理员权限未生效，请检查系统权限"
        );
        if grant {
            verify(&self.installed.join(SMART), SMART_HASH)?;
            verify(&self.installed.join(GATE), GATE_HASH)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::{fs::symlink, process::ExitStatusExt};

    #[tokio::test]
    async fn signed_bundle_recovers_only_from_the_finder_bundle_flag() -> Result<()> {
        use std::process::Command;

        let tmp = tempfile::tempdir()?;
        let app = tmp.path().join("Finder test.app");
        let contents = app.join("Contents");
        let source = tmp.path().join("test.c");
        let resource = contents.join("Resources/example.txt");
        fs::create_dir_all(contents.join("MacOS"))?;
        fs::create_dir_all(contents.join("Resources"))?;
        fs::write(&resource, "signed")?;
        fs::write(&source, "int main(void) { return 0; }")?;
        fs::write(
            contents.join("Info.plist"),
            r#"<plist version="1.0"><dict>
            <key>CFBundleExecutable</key><string>test</string>
            <key>CFBundleIdentifier</key><string>org.example.finder-test</string>
            <key>CFBundlePackageType</key><string>APPL</string>
        </dict></plist>"#,
        )?;
        assert!(
            Command::new("/usr/bin/cc")
                .arg(&source)
                .arg("-o")
                .arg(contents.join("MacOS/test"))
                .status()?
                .success()
        );
        assert!(
            Command::new("/usr/bin/codesign")
                .args(["--sign", "-", "--timestamp=none"])
                .arg(&app)
                .status()?
                .success()
        );
        verify_bundle(&app).await?;

        let mark = |path: &Path, flags: &str| -> Result<()> {
            let data = format!("{:016}{flags}{:044}", 0, 0);
            assert!(
                Command::new("/usr/bin/xattr")
                    .args(["-wx", "com.apple.FinderInfo", &data])
                    .arg(path)
                    .status()?
                    .success()
            );
            Ok(())
        };
        let checked = || {
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(&app)
                .output()
                .unwrap()
                .status
                .success()
        };
        mark(&app, "2000")?;
        assert!(!checked());
        let alias = tmp.path().join("link.app");
        symlink(&app, &alias)?;
        assert!(!clear_finder_bundle_flag(&alias).unwrap_or(false));
        verify_bundle(&app).await?;
        assert!(checked());

        mark(&app, "2400")?; // Also has a custom icon.
        assert!(
            verify_bundle(&app)
                .await
                .unwrap_err()
                .to_string()
                .contains("访达")
        );
        assert!(!checked());
        mark(&app, "2000")?;
        fs::write(&resource, "changed")?;
        assert!(verify_bundle(&app).await.is_err());
        assert!(!checked());
        Ok(())
    }

    #[test]
    fn approved_smart_uses_admin_with_and_without_tun() -> Result<()> {
        assert!(!SmartTun::use_admin(false, false)?);
        assert!(SmartTun::use_admin(false, true).is_err());
        assert!(SmartTun::use_admin(true, false)?);
        assert!(SmartTun::use_admin(true, true)?);
        Ok(())
    }

    #[test]
    fn cancelled_prompt_and_failed_install_are_not_grants() -> Result<()> {
        let reply = |status, text: &[u8]| Output {
            status: std::process::ExitStatus::from_raw(status),
            stdout: text.into(),
            stderr: Vec::new(),
        };
        assert!(!approved(reply(0, b"cancel\n"))?);
        assert!(approved(reply(0, b"ok\n"))?);
        assert!(approved(reply(256, b"ok\n")).is_err());
        assert!(approved(reply(0, b"")).is_err());
        Ok(())
    }

    #[test]
    fn installer_checks_the_staged_copy_before_replacing_an_approval() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let base = tmp.path().join("tools");
        let bundle = tmp.path().join("Clash Party's NSH.app");
        fs::create_dir(&bundle)?;
        fs::write(bundle.join(GATE), b"abc")?;
        fs::write(bundle.join(SMART), b"abc")?;
        const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        verify(&bundle.join(GATE), Some(HASH))?;
        let alias = bundle.join("link");
        symlink(bundle.join(GATE), &alias)?;
        assert!(verify(&alias, Some(HASH)).is_err());

        // Exercise the real staging/rollback commands with ordinary dummy
        // files, without the system prompt, system paths or privileged modes.
        let uid = tmp.path().metadata()?.uid();
        let install = INSTALL
            .replace("0:755", &format!("{uid}:755"))
            .replace("4755", "555");
        let run = |build| -> Result<bool> {
            let out = std::process::Command::new("/bin/sh")
                .env_clear()
                .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                .args(["-eu", "-c", &install, "test"])
                .arg(&base)
                .args(["user", build])
                .arg(&bundle)
                .args([HASH, HASH])
                .output()?;
            Ok(out.status.success())
        };
        assert!(run("first")?);
        let previous = base.join("user/first/mihomo-smart");
        assert_eq!(fs::read(&previous)?, b"abc");
        fs::write(bundle.join(SMART), b"changed")?;
        assert!(!run("second")?);
        assert_eq!(fs::read(&previous)?, b"abc");
        fs::write(bundle.join(SMART), b"abc")?;
        assert!(run("second")?);
        assert!(!previous.exists());
        assert!(base.join("user/second/smart-tun").is_file());
        assert!(run("remove")?);
        assert!(!base.join("user").exists());
        Ok(())
    }
}
