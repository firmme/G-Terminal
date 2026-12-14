//! Local-agent transport. No secret-key file or password is read on this path.
use super::Client;
use anyhow::{Context, Result, bail, ensure};
use russh::{
    client,
    keys::{
        agent::client::AgentClient,
        ssh_key::{HashAlg, PublicKey},
    },
};
use std::time::Duration;

#[cfg(windows)]
type AgentTransport = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type AgentTransport = tokio::net::UnixStream;

#[cfg(target_os = "macos")]
static USE_1PASSWORD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
pub fn set_macos_1password(enabled: bool) {
    USE_1PASSWORD.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
pub async fn agent_socket_path() -> Result<std::path::PathBuf> {
    use std::path::PathBuf;
    if USE_1PASSWORD.load(std::sync::atomic::Ordering::Relaxed) {
        let user_dirs = directories::UserDirs::new().context("找不到当前用户的主目录")?;
        return Ok(user_dirs
            .home_dir()
            .join("Library/Group Containers/2BUA8C4S2C.com.1password/t/agent.sock"));
    }
    if let Some(path) = std::env::var_os("SSH_AUTH_SOCK")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return Ok(path);
    }
    // A Finder-launched app need not inherit the shell's socket variable.
    let output = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::task::spawn_blocking(|| {
            std::process::Command::new("/bin/launchctl")
                .args(["getenv", "SSH_AUTH_SOCK"])
                .output()
        }),
    )
    .await
    .context("查找系统 SSH Agent 地址超时")???;
    let path = PathBuf::from(std::str::from_utf8(&output.stdout)?.trim_end_matches(['\r', '\n']));
    ensure!(
        output.status.success() && path.is_absolute(),
        "系统没有提供 SSH Agent 地址"
    );
    Ok(path)
}

#[cfg(all(test, unix))]
tokio::task_local! {
    pub(super) static TEST_SOCKET: std::path::PathBuf;
}

#[cfg(any(windows, unix))]
async fn connect_local() -> Result<AgentClient<AgentTransport>> {
    #[cfg(all(test, unix))]
    if let Ok(socket) = TEST_SOCKET.try_with(Clone::clone) {
        return Ok(AgentClient::connect_uds(socket).await?);
    }
    #[cfg(windows)]
    let connection = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent");
    #[cfg(target_os = "macos")]
    let connection = AgentClient::connect_uds(agent_socket_path().await?);
    #[cfg(all(unix, not(target_os = "macos")))]
    let connection = AgentClient::connect_env();
    tokio::time::timeout(Duration::from_secs(3), connection)
        .await
        .context("连接本机 SSH Agent 超时")?
        .context("无法连接本机 SSH Agent，请先启用 Agent")
}

pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// Select exactly one key: never try every identity against the server.
pub fn select_key(keys: &[PublicKey], expected: &str) -> Result<PublicKey> {
    if !expected.is_empty() {
        return keys
            .iter()
            .find(|key| fingerprint(key) == expected)
            .cloned()
            .context("SSH Agent 中没有所选密钥，请在设置中导入或重新选择");
    }
    let Some(first) = keys.first() else {
        bail!("SSH Agent 未加载任何密钥，请在设置中导入");
    };
    let first_id = fingerprint(first);
    ensure!(
        keys.iter().all(|key| fingerprint(key) == first_id),
        "SSH Agent 中有多把密钥，请先在连接设置中选择一把"
    );
    Ok(first.clone())
}

#[cfg(any(windows, unix))]
pub async fn list_keys() -> Result<Vec<PublicKey>> {
    read_keys(&mut connect_local().await?).await
}

#[cfg(any(windows, unix))]
async fn read_keys(agent: &mut AgentClient<AgentTransport>) -> Result<Vec<PublicKey>> {
    tokio::time::timeout(Duration::from_secs(5), agent.request_identities())
        .await
        .context("读取 SSH Agent 密钥列表超时")?
        .context("无法读取 SSH Agent 密钥列表")
}

/// Request removal by public identity; verify it no longer appears.
pub async fn remove_key(key: &PublicKey) -> Result<()> {
    #[cfg(any(windows, unix))]
    {
        let mut agent = connect_local().await?;
        tokio::time::timeout(Duration::from_secs(5), agent.remove_identity(key))
            .await
            .context("从 SSH Agent 移除密钥超时")?
            .context("无法从 SSH Agent 移除密钥")?;
        let removed = fingerprint(key);
        ensure!(
            read_keys(&mut agent)
                .await?
                .iter()
                .all(|k| fingerprint(k) != removed),
            "SSH Agent 没有移除所选密钥"
        );
        Ok(())
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = key;
        bail!("当前系统不支持本机 SSH Agent")
    }
}

#[cfg(not(any(windows, unix)))]
pub async fn list_keys() -> Result<Vec<PublicKey>> {
    bail!("当前系统不支持本机 SSH Agent")
}

pub(super) async fn authenticate(
    handle: &mut client::Handle<Client>,
    user: String,
    expected: &str,
) -> Result<()> {
    #[cfg(any(windows, unix))]
    {
        let mut agent = connect_local().await?;
        authenticate_with(handle, user, expected, &mut agent).await
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (handle, user, expected);
        bail!("当前系统不支持本机 SSH Agent")
    }
}

#[cfg(any(windows, unix))]
async fn authenticate_with(
    handle: &mut client::Handle<Client>,
    user: String,
    expected: &str,
    agent: &mut AgentClient<AgentTransport>,
) -> Result<()> {
    let key = select_key(&read_keys(agent).await?, expected)?;
    let hash = handle.best_supported_rsa_hash().await?.flatten();
    let auth = tokio::time::timeout(
        Duration::from_secs(120),
        handle.authenticate_publickey_with(user, key, hash, agent),
    )
    .await
    .context("SSH Agent 签名或认证超时")?
    .context("SSH Agent 无法为本次登录签名")?;
    ensure!(auth.success(), "服务器未授权所选 SSH Agent 公钥");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_selected_key_or_single_distinct_key_is_eligible() {
        let make = || {
            use russh::keys::ssh_key::{Algorithm, PrivateKey, rand_core::OsRng};
            PrivateKey::random(&mut OsRng, Algorithm::Ed25519)
                .unwrap()
                .public_key()
                .clone()
        };
        let a = make();
        let b = make();
        assert!(select_key(&[], "").is_err());
        assert_eq!(select_key(&[a.clone(), a.clone()], "").unwrap(), a);
        assert!(select_key(&[a.clone(), b.clone()], "").is_err());
        assert!(select_key(&[a.clone()], &fingerprint(&b)).is_err());
        assert_eq!(select_key(&[a, b.clone()], &fingerprint(&b)).unwrap(), b);
    }
}
