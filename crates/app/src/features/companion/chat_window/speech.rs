use gentle_core::transcript::{Block, Item};

pub(super) fn latest(items: &[Item]) -> Option<&[Block]> {
    items.iter().rev().find_map(|item| match item {
        Item::Assistant {
            blocks,
            streaming: false,
            error: None,
        } if blocks
            .iter()
            .any(|b| matches!(b, Block::Text(t) if !t.trim().is_empty())) =>
        {
            Some(blocks.as_slice())
        }
        _ => None,
    })
}

fn reply(blocks: &[Block]) -> String {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(windows)]
pub(super) fn speak(blocks: &[Block]) -> impl Future<Output = std::io::Result<bool>> + use<> {
    use smol::{io::AsyncWriteExt, process::Command};
    use std::process::Stdio;

    // Same fixed system executable as alerts/sound.rs. Only the Windows
    // desktop voices; stdin is UTF-8 data, never command source or SSML.
    const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voice = $synth.GetInstalledVoices() | Where-Object {
    $_.Enabled -and $_.VoiceInfo.Name -like 'Microsoft * Desktop'
} | Select-Object -First 1
if (!$voice) { exit 1 }
$synth.SelectVoice($voice.VoiceInfo.Name)
$reader = [IO.StreamReader]::new([Console]::OpenStandardInput(), [Text.Encoding]::UTF8)
$synth.Speak($reader.ReadToEnd())
"#;
    let message = reply(blocks);
    async move {
        let mut child = Command::from(pi_rpc::command(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        ))
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
        let mut stdin = child.stdin.take().expect("piped speech input");
        stdin.write_all(message.as_bytes()).await?;
        drop(stdin);
        Ok(child.status().await?.success())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gentle_dot_speaks_only_completed_reply_text_as_plain_data() {
        let mut items = vec![
            Item::Assistant {
                blocks: vec![Block::Text("in progress".into())],
                streaming: true,
                error: None,
            },
            Item::Assistant {
                blocks: vec![Block::Text("failed".into())],
                streaming: false,
                error: Some("error".into()),
            },
            Item::Assistant {
                blocks: vec![Block::Thinking("private".into()), Block::ToolCall],
                streaming: false,
                error: None,
            },
            Item::User {
                text: "private prompt".into(),
                images: vec![],
            },
        ];
        assert!(latest(&items).is_none());
        let completed = |blocks| Item::Assistant {
            blocks,
            streaming: false,
            error: None,
        };
        items.insert(0, completed(vec![Block::Text("older".into())]));
        items.insert(
            1,
            completed(vec![
                Block::Text("¡Hola!".into()),
                Block::Thinking("private".into()),
                Block::ToolCall,
                Block::Text("$(literal) <speak>".into()),
            ]),
        );
        assert_eq!(reply(latest(&items).unwrap()), "¡Hola!\n$(literal) <speak>");
    }
}
