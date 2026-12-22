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

/// Apostrophes typographiques (U+2018 à U+201B) : PowerShell les traite comme `'`, elles ferment donc une chaîne '...'.
fn is_curly_quote(c: char) -> bool {
    ('\u{2018}'..='\u{201B}').contains(&c)
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if is_curly_quote(c) => out.push_str(&format!("&#{};", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Identité Windows d'Almanach pour les notifications (nom + icône dans l'en-tête du toast et dans Paramètres > Notifications).
pub const APP_ID: &str = "Almanach.Desktop";

/// Chaîne PowerShell entre apostrophes simples : les apostrophes du contenu (droites ou typographiques) sont doublées.
fn ps_quote(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        out.push(c);
        if c == '\'' || is_curly_quote(c) {
            out.push(c);
        }
    }
    out.push('\'');
    out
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

/// Taille au-delà de laquelle `notify.log` est mis de côté (`notify.old.log`, un seul gardé).
#[cfg(any(windows, test))]
const LOG_MAX: u64 = 256 * 1024;

#[cfg(any(windows, test))]
fn append_log(path: &std::path::Path, line: &str) {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(path).map(|m| m.len() > LOG_MAX).unwrap_or(false) {
        let _ = std::fs::rename(path, path.with_extension("old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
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
        append_log(&log_path(), &line);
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
    /// PowerShell ferme une chaîne '...' sur les quatre apostrophes typographiques comme sur ' : aucune ne doit rester brute, sauf doublée dans un chemin.
    #[test]
    fn typographic_quotes_cannot_close_the_powershell_string() {
        let s = script("L\u{2019}étable\u{2018}; calc; \u{201A}", "\u{201B}x", None);
        assert!(!s.chars().any(is_curly_quote), "{s}");
        assert!(s.contains("L&#8217;étable&#8216;; calc; &#8218;") && s.contains("&#8219;x"));
        assert_eq!(ps_quote("D\u{2019}Artagnan\\l'icône"), "'D\u{2019}\u{2019}Artagnan\\l''icône'");
    }

    #[test]
    fn log_is_rotated_when_too_big() {
        let dir = std::env::temp_dir().join(format!("almanach_log_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("notify.log");
        append_log(&path, "a");
        append_log(&path, "b");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\nb\n");
        std::fs::write(&path, vec![b'x'; LOG_MAX as usize + 1]).unwrap();
        append_log(&path, "c");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "c\n");
        assert_eq!(std::fs::metadata(dir.join("notify.old.log")).unwrap().len(), LOG_MAX + 1);
        let _ = std::fs::remove_dir_all(dir);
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
