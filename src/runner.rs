use crate::config::Cmd;
use anyhow::{Context, Result};
use std::{
    ffi::OsString,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
struct Group(Vec<Child>);
impl Drop for Group {
    fn drop(&mut self) {
        for child in &mut self.0 {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = kill_tree::blocking::kill_tree(child.id());
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}
pub fn run(root: &Path, commands: Vec<Cmd>, extra: &[OsString], _allow_exec: bool) -> Result<u8> {
    let mut serial = Vec::new();
    let mut services = Vec::new();
    for (i, c) in commands.iter().enumerate() {
        let program = Path::new(&c.cmd);
        let mut cmd = Command::new(if program.components().count() > 1 {
            root.join(program)
        } else {
            program.to_owned()
        });
        cmd.current_dir(root.join(&c.run_dir)).args(&c.args);
        if i + 1 == commands.len() {
            cmd.args(extra);
        }
        if !(c.inherit_stdio.unwrap_or(!c.always_run) || c.always_run_receive_input) {
            cmd.stdin(Stdio::null());
        }
        if c.always_run {
            services.push(cmd);
        } else {
            serial.push(cmd);
        }
    }
    // 单命令直接接管前台，避免 Ctrl+C 后外层先退出，子进程的尾部日志覆盖 Shell 提示符。
    #[cfg(unix)]
    if _allow_exec
        && services.is_empty()
        && let [cmd] = serial.as_mut_slice()
    {
        use std::os::unix::process::CommandExt;
        return Err(cmd.exec())
            .with_context(|| format!("无法执行 {:?}，请检查 PATH 和安装位置", cmd.get_program()));
    }
    for mut cmd in serial {
        let status = cmd
            .status()
            .with_context(|| format!("无法执行 {:?}，请检查 PATH 和安装位置", cmd.get_program()))?;
        if !status.success() {
            return Ok(status.code().unwrap_or(1) as u8);
        }
    }
    if services.is_empty() {
        return Ok(0);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::SeqCst))?;
    let mut group = Group(Vec::new());
    for mut cmd in services {
        group.0.push(
            cmd.spawn()
                .with_context(|| format!("无法启动 {:?}", cmd.get_program()))?,
        );
    }
    while !stop.load(Ordering::SeqCst) {
        for child in &mut group.0 {
            if let Some(status) = child.try_wait()? {
                return Ok(status.code().unwrap_or(1) as u8);
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(130)
}
