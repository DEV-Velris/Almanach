//! Le mot de passe d'un serveur : un texte jamais affiché et effacé de la mémoire après usage, et sa seule place sur le disque, le
//! gestionnaire d'identifiants Windows.

/// Longueur maximale, en octets (Windows refuse plus de 2560).
pub const MAX_PASSWORD: usize = 512;

pub struct Password(String);

impl Password {
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Pour le champ de saisie. La place est déjà réservée : un texte qui s'allonge ne laisse pas de copie derrière lui.
    pub fn edit(&mut self) -> &mut String {
        &mut self.0
    }

    fn wipe(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        for b in bytes.iter_mut() {
            // SAFETY: `b` est une référence valide ; l'écriture « volatile » n'est pas supprimée par le compilateur.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        for b in bytes.spare_capacity_mut() {
            // SAFETY: même chose, pour la place réservée mais pas utilisée.
            unsafe { std::ptr::write_volatile(b, std::mem::MaybeUninit::new(0)) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

impl Default for Password {
    fn default() -> Self {
        Self(String::with_capacity(MAX_PASSWORD))
    }
}

impl From<&str> for Password {
    fn from(text: &str) -> Self {
        let mut out = Self::default();
        out.0.push_str(text);
        out
    }
}

impl Clone for Password {
    fn clone(&self) -> Self {
        self.expose().into()
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(…)")
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Serveurs dont le joueur veut que le mot de passe soit retenu, en ce moment. L'interface en décide, le fil du réseau écrit : le même
/// verrou couvre la décision et l'écriture, pour qu'une connexion en cours ne remette pas ce qui vient d'être effacé.
static ALLOWED: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

/// « Retenir » est coché pour ce serveur.
pub fn allow(target: &str) {
    ALLOWED.lock().unwrap().insert(target.into());
}

/// Efface le mot de passe retenu ; plus rien ne sera écrit pour ce serveur avant un nouvel `allow`.
pub fn forget(target: &str) {
    let mut allowed = ALLOWED.lock().unwrap();
    allowed.remove(target);
    vault::delete(target);
}

/// Confie un mot de passe accepté à Windows, si le joueur le veut toujours. `None` : il ne le veut pas, et rien ne reste ;
/// `Some(false)` : Windows n'a pas pu.
pub fn keep(target: &str, user: &str, password: &Password) -> Option<bool> {
    let allowed = ALLOWED.lock().unwrap();
    if !allowed.contains(target) {
        vault::delete(target);
        return None;
    }
    Some(vault::write(target, user, password))
}

/// Gestionnaire d'identifiants Windows. `target` nomme le protocole, le compte, l'hôte et le port : changer l'un d'eux, c'est ne plus
/// trouver le mot de passe.
#[cfg(windows)]
pub mod vault {
    use super::{Password, MAX_PASSWORD};
    use std::ffi::c_void;
    use std::ptr::null_mut;

    const GENERIC: u32 = 1;
    /// reste sur ce PC, pour ce compte Windows
    const LOCAL_MACHINE: u32 = 2;

    /// CREDENTIALW
    #[repr(C)]
    struct Credential {
        flags: u32,
        kind: u32,
        target: *mut u16,
        comment: *mut u16,
        last_written: [u32; 2],
        blob_size: u32,
        blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut c_void,
        alias: *mut u16,
        user: *mut u16,
    }
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<Credential>() == 80);

    #[link(name = "advapi32")]
    extern "system" {
        fn CredReadW(target: *const u16, kind: u32, flags: u32, out: *mut *mut Credential) -> i32;
        fn CredWriteW(credential: *const Credential, flags: u32) -> i32;
        fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32;
        fn CredFree(memory: *mut c_void);
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().filter(|c| *c != 0).chain(std::iter::once(0)).collect()
    }

    pub fn read(target: &str) -> Option<Password> {
        let name = wide(target);
        let mut found: *mut Credential = null_mut();
        // SAFETY: `name` finit par zéro. En cas de succès `found` désigne un bloc de Windows, lu dans la taille qu'il annonce, effacé
        // puis rendu une seule fois.
        unsafe {
            if CredReadW(name.as_ptr(), GENERIC, 0, &mut found) == 0 || found.is_null() {
                return None;
            }
            let (blob, size) = ((*found).blob, (*found).blob_size as usize);
            let mut password = None;
            if !blob.is_null() && (1..=MAX_PASSWORD).contains(&size) {
                password = std::str::from_utf8(std::slice::from_raw_parts(blob, size)).ok().map(Password::from);
                for i in 0..size {
                    std::ptr::write_volatile(blob.add(i), 0);
                }
            }
            CredFree(found.cast());
            password
        }
    }

    pub fn write(target: &str, user: &str, password: &Password) -> bool {
        let text = password.expose();
        if text.is_empty() || text.len() > MAX_PASSWORD {
            return false;
        }
        let (mut name, mut user) = (wide(target), wide(user));
        let credential = Credential {
            flags: 0,
            kind: GENERIC,
            target: name.as_mut_ptr(),
            comment: null_mut(),
            last_written: [0; 2],
            blob_size: text.len() as u32,
            blob: text.as_ptr().cast_mut(),
            persist: LOCAL_MACHINE,
            attribute_count: 0,
            attributes: null_mut(),
            alias: null_mut(),
            user: user.as_mut_ptr(),
        };
        // SAFETY: les pointeurs restent valides pendant l'appel, qui recopie tout et ne modifie rien.
        unsafe { CredWriteW(&credential, 0) != 0 }
    }

    pub fn delete(target: &str) {
        let name = wide(target);
        // SAFETY: `name` finit par zéro ; une entrée absente est une simple erreur.
        unsafe { CredDeleteW(name.as_ptr(), GENERIC, 0) };
    }
}

/// Hors Windows (tests) : en mémoire seulement.
#[cfg(not(windows))]
pub mod vault {
    use super::{Password, MAX_PASSWORD};
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    static KEPT: Mutex<BTreeMap<String, Password>> = Mutex::new(BTreeMap::new());

    pub fn read(target: &str) -> Option<Password> {
        KEPT.lock().unwrap().get(target).cloned()
    }

    pub fn write(target: &str, _user: &str, password: &Password) -> bool {
        if password.is_empty() || password.expose().len() > MAX_PASSWORD {
            return false;
        }
        KEPT.lock().unwrap().insert(target.into(), password.clone());
        true
    }

    pub fn delete(target: &str) {
        KEPT.lock().unwrap().remove(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_never_printed() {
        let p = Password::from("sésame");
        assert!(!format!("{p:?} {:?}", Some(p.clone())).contains("same"));
        let mut gone = p.clone();
        gone.wipe();
        assert!(gone.is_empty() && p.expose() == "sésame");
    }

    #[test]
    fn a_kept_password_belongs_to_one_target() {
        assert!(vault::write("Almanach:test-a", "u", &"un".into()));
        assert_eq!(vault::read("Almanach:test-a").unwrap().expose(), "un");
        assert!(vault::read("Almanach:test-b").is_none());
        assert!(!vault::write("Almanach:test-b", "u", &"x".repeat(MAX_PASSWORD + 1).as_str().into()));
        vault::delete("Almanach:test-a");
        assert!(vault::read("Almanach:test-a").is_none());
    }
}
