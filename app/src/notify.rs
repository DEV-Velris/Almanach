//! Notifications Windows (toast) via PowerShell : aucune dépendance, un processus court par notification.

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for ch in data.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// Identité Windows d'Almanach pour les notifications (nom + icône dans l'en-tête du toast et dans Paramètres > Notifications).
pub const APP_ID: &str = "Almanach.Desktop";

/// Chaîne PowerShell entre apostrophes simples : les apostrophes du contenu sont doublées.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Script PowerShell du toast (titre et texte échappés pour XML ; plus aucune apostrophe brute, donc sûr dans '...').
///
/// `icon` = chemin d'un PNG : le script enregistre (clé utilisateur, sans droits admin) l'identité `APP_ID` avec le nom « Almanach »
/// et cette icône, puis envoie le toast sous cette identité. Si l'enregistrement échoue, repli sur l'identité PowerShell
/// (toast avec le logo PowerShell plutôt que pas de toast : Windows ignore les toasts d'une identité inconnue).
pub fn script(title: &str, body: &str, icon: Option<&str>) -> String {
    let register = match icon {
        Some(path) => format!(
            "$key = 'HKCU:\\Software\\Classes\\AppUserModelId\\{APP_ID}'\n\
             New-Item -Path $key -Force | Out-Null\n\
             New-ItemProperty -Path $key -Name DisplayName -Value 'Almanach' -PropertyType String -Force | Out-Null\n\
             New-ItemProperty -Path $key -Name IconUri -Value {} -PropertyType String -Force | Out-Null\n\
             if ((Get-ItemProperty -Path $key -Name DisplayName).DisplayName -eq 'Almanach') {{ $aid = '{APP_ID}' }}\n",
            ps_quote(path)
        ),
        None => String::new(),
    };
    format!(
        "$ErrorActionPreference='SilentlyContinue'\n\
         $aid = '{{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}}\\WindowsPowerShell\\v1.0\\powershell.exe'\n\
         {register}\
         [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null\n\
         [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null\n\
         $x = New-Object Windows.Data.Xml.Dom.XmlDocument\n\
         $x.LoadXml('<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>')\n\
         $t = [Windows.UI.Notifications.ToastNotification]::new($x)\n\
         [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($aid).Show($t)\n",
        xml_escape(title),
        xml_escape(body)
    )
}

pub fn encoded(script: &str) -> String {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    b64(&utf16)
}

/// Journal des notifications (résultat de PowerShell), pour comprendre pourquoi un toast n'apparaît pas.
pub fn log_path() -> std::path::PathBuf {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_default();
    base.join("Almanach").join("notify.log")
}

/// Plusieurs nouvelles alertes arrivées en même temps : un seul message au lieu d'un toast par alerte.
/// Renvoie (titre, texte) : « 4 nouvelles alertes » + les 3 premières, puis « … et N autres ».
pub fn digest(titles: &[String], lang: crate::settings::Lang) -> (String, String) {
    let fr = lang == crate::settings::Lang::Fr;
    let n = titles.len();
    let head = if fr { format!("{n} nouvelles alertes") } else { format!("{n} new alerts") };
    let mut body: Vec<String> = titles.iter().take(3).cloned().collect();
    if n > 3 {
        body.push(if fr { format!("… et {} autre{}", n - 3, if n - 3 > 1 { "s" } else { "" }) } else { format!("… and {} more", n - 3) });
    }
    (head, body.join("\n"))
}

#[cfg(windows)]
pub fn toast(title: &str, body: &str) {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    let icon = crate::brand::notification_icon_path();
    let enc = encoded(&script(title, body, icon.as_ref().and_then(|p| p.to_str())));
    let title = title.to_string();
    let child = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-EncodedCommand", &enc])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
    std::thread::spawn(move || {
        let line = match child {
            Ok(c) => match c.wait_with_output() {
                Ok(o) => format!("{title} -> exit {:?} stdout={:?} stderr={:?}", o.status.code(), String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim()),
                Err(e) => format!("{title} -> attente impossible : {e}"),
            },
            Err(e) => format!("{title} -> lancement impossible : {e}"),
        };
        if let Some(dir) = log_path().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path()) {
            let _ = writeln!(f, "{line}");
        }
    });
}

#[cfg(not(windows))]
pub fn toast(title: &str, body: &str) {
    eprintln!("[toast] {title} — {body}");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn digest_groups_new_alerts() {
        use crate::settings::Lang;
        let t: Vec<String> = ["a", "b", "c", "d", "e"].iter().map(|x| x.to_string()).collect();
        assert_eq!(digest(&t[..2], Lang::Fr), ("2 nouvelles alertes".to_string(), "a\nb".to_string()));
        assert_eq!(digest(&t, Lang::Fr), ("5 nouvelles alertes".to_string(), "a\nb\nc\n… et 2 autres".to_string()));
        assert_eq!(digest(&t[..4], Lang::En), ("4 new alerts".to_string(), "a\nb\nc\n… and 1 more".to_string()));
        assert_eq!(digest(&t[..4], Lang::Fr).1, "a\nb\nc\n… et 1 autre");
    }

    #[test]
    fn base64_known_values() {
        assert_eq!(b64(b"Man"), "TWFu");
        assert_eq!(b64(b"Ma"), "TWE=");
        assert_eq!(b64(b"M"), "TQ==");
    }
    #[test]
    fn escapes_xml_and_quotes() {
        let s = script("Champ 115 : pH <bas> & l'eau", "x\"y", None);
        assert!(s.contains("pH &lt;bas&gt; &amp; l&apos;eau"));
        assert!(!s.contains("l'eau"));
    }
    #[test]
    fn registers_own_identity_with_fallback() {
        let s = script("t", "b", Some(r"C:\Users\O'Brien\AppData\Roaming\Almanach\icon.png"));
        // identité Almanach enregistrée, apostrophe du chemin doublée, repli PowerShell gardé et utilisé tant que l'enregistrement n'est pas confirmé
        assert!(s.contains(r"HKCU:\Software\Classes\AppUserModelId\Almanach.Desktop"));
        assert!(s.contains("O''Brien"));
        assert!(s.contains("$aid = '{1AC14E77"));
        assert!(s.contains("-eq 'Almanach') { $aid = 'Almanach.Desktop' }"));
        assert!(s.contains("CreateToastNotifier($aid)"));
        // sans icône : pas de registre touché
        assert!(!script("t", "b", None).contains("HKCU"));
    }
}
