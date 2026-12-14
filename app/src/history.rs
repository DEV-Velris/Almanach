//! Historique local (SQLite), une base par sauvegarde. On n'y garde que ce que le jeu ne conserve pas (argent dans le temps, etc.).
use rusqlite::{params, Connection};
use std::path::PathBuf;

/// Une ligne du journal d'alertes.
#[derive(Clone, Debug)]
pub struct AlertRow {
    pub id: i64,
    pub kind: String,
    pub obj_id: String,
    pub subject: String,
    pub detail: String,
    pub value: f64,
    pub severity: i64,
    pub day: i64,
    pub clock: String,
    pub resolved: bool,
    pub read: bool,
}

/// Alerte mise en sourdine pour quelques jours de jeu (clé = `kind:id`, comme `Alert::key`).
#[derive(Clone, Debug, PartialEq)]
pub struct Snoozed {
    pub key: String,
    pub kind: String,
    pub subject: String,
    pub value: f64,
    /// jour de jeu (monotone) à partir duquel l'alerte peut revenir
    pub until_day: i64,
}

#[derive(Default, Clone)]
pub struct HistoryView {
    /// jour de jeu (monotone) de la dernière lecture
    pub game_day: i64,
    /// alertes en sourdine
    pub snoozed: Vec<Snoozed>,
    /// niveaux des stocks d'usine (`in:<site>:<produit>`) et de nourriture / paille / eau (`food:<id>`, `straw:<id>`, `water:<id>`) sur 10 jours : (heure de jeu, niveau)
    pub levels: std::collections::HashMap<String, Vec<(f64, f64)>>,
    /// (heure de jeu absolue = jour*24+heure, argent)
    pub money: Vec<(f64, f64)>,
    /// stock par produit (type de produit -> (heure de jeu, litres)) sur 30 jours
    pub stock: std::collections::HashMap<String, Vec<(f64, f64)>>,
    /// meilleur prix de vente par produit (type de produit -> (heure de jeu, € par litre)) sur 30 jours
    pub prices: std::collections::HashMap<String, Vec<(f64, f64)>>,
    /// consommation moyenne de carburant par machine (id -> litres par heure moteur allumé en charge, nombre de mesures)
    pub fuel_avg: std::collections::HashMap<String, (f64, u64)>,
    pub save_key: String,
    /// alertes actuellement actives (pour « À surveiller »)
    pub current: Vec<crate::alerts::Alert>,
    /// journal (le plus récent d'abord)
    pub journal: Vec<AlertRow>,
    pub unread: usize,
    /// demande de rechargement du journal (posée par l'interface après « lu »)
    pub dirty: bool,
    /// champs que l'utilisateur traite comme pâturages (exclus des alertes « prêt à récolter », etc.)
    pub ignored: Vec<String>,
    /// seuils d'alerte personnalisés des usines (voir `pages::productions::threshold_key`) : clé -> pourcentage
    pub prod_thr: std::collections::HashMap<String, f64>,
}

pub struct History {
    conn: Connection,
}

pub fn base_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))).unwrap_or_default();
    base.join("Almanach").join("saves")
}

/// « Le Mechet · 4 » -> « Le_Mechet_4 » (nom de fichier sûr)
pub fn save_key(map: &str, index: i64) -> String {
    let clean: String = map.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    format!("{clean}_{index}")
}

impl History {
    pub fn open_at(path: &std::path::Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS money (hour INTEGER PRIMARY KEY, amount REAL NOT NULL);
             CREATE TABLE IF NOT EXISTS alerts (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT NOT NULL, kind TEXT NOT NULL, obj_id TEXT NOT NULL,
                 subject TEXT NOT NULL, detail TEXT NOT NULL, value REAL NOT NULL, severity INTEGER NOT NULL,
                 day INTEGER NOT NULL, clock TEXT NOT NULL, raised_hour INTEGER NOT NULL, resolved_hour INTEGER,
                 read INTEGER NOT NULL DEFAULT 0);
             CREATE INDEX IF NOT EXISTS alerts_open ON alerts(resolved_hour);
             CREATE TABLE IF NOT EXISTS stock (hour INTEGER NOT NULL, fill TEXT NOT NULL, liters REAL NOT NULL, PRIMARY KEY (hour, fill));
             CREATE TABLE IF NOT EXISTS fuel (id TEXT PRIMARY KEY, sum REAL NOT NULL, n INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS ignored_fields (id TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS prod_thresholds (key TEXT PRIMARY KEY, pct REAL NOT NULL);
             CREATE TABLE IF NOT EXISTS prices (hour INTEGER NOT NULL, fill TEXT NOT NULL, price REAL NOT NULL, PRIMARY KEY (hour, fill));
             CREATE TABLE IF NOT EXISTS levels (key TEXT NOT NULL, hour INTEGER NOT NULL, level REAL NOT NULL, PRIMARY KEY (key, hour));
             CREATE TABLE IF NOT EXISTS snoozed (key TEXT PRIMARY KEY, kind TEXT NOT NULL, subject TEXT NOT NULL, value REAL NOT NULL, until_day INTEGER NOT NULL);",
        )?;
        // le journal ne garde que les alertes encore valables : on purge les anciennes lignes « résolues »
        conn.execute("DELETE FROM alerts WHERE resolved_hour IS NOT NULL", [])?;
        Ok(Self { conn })
    }

    pub fn open(key: &str) -> rusqlite::Result<Self> {
        Self::open_at(&base_dir().join(format!("{key}.sqlite")))
    }

    /// Un point par heure de jeu et par produit : le meilleur prix de vente du moment (60 jours gardés).
    pub fn record_prices(&self, hour: i64, best: &std::collections::HashMap<String, f64>) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (fill, price) in best {
            tx.execute("INSERT OR REPLACE INTO prices(hour, fill, price) VALUES (?1, ?2, ?3)", params![hour, fill, price])?;
        }
        tx.execute("DELETE FROM prices WHERE hour < ?1", params![hour - 60 * 24])?;
        tx.commit()
    }

    pub fn prices_since(&self, from_hour: i64) -> rusqlite::Result<std::collections::HashMap<String, Vec<(f64, f64)>>> {
        let mut st = self.conn.prepare("SELECT fill, hour, price FROM prices WHERE hour >= ?1 ORDER BY hour")?;
        let rows = st.query_map(params![from_hour], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as f64, r.get::<_, f64>(2)?)))?;
        let mut out: std::collections::HashMap<String, Vec<(f64, f64)>> = std::collections::HashMap::new();
        for r in rows {
            let (k, h, p) = r?;
            out.entry(k).or_default().push((h, p));
        }
        Ok(out)
    }

    /// Un point par heure de jeu (la dernière valeur de l'heure remplace la précédente).
    pub fn record_money(&self, hour_index: i64, amount: f64) -> rusqlite::Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO money(hour, amount) VALUES (?1, ?2)", params![hour_index, amount])?;
        Ok(())
    }

    /// Alertes encore ouvertes : clé -> id de ligne
    pub fn open_alerts(&self) -> rusqlite::Result<std::collections::HashMap<String, i64>> {
        let mut st = self.conn.prepare("SELECT key, id FROM alerts WHERE resolved_hour IS NULL")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        rows.collect()
    }

    pub fn insert_alert(&self, a: &crate::alerts::Alert, day: i64, clock: &str, hour: i64, read: bool) -> rusqlite::Result<i64> {
        self.conn.execute(
            "INSERT INTO alerts(key, kind, obj_id, subject, detail, value, severity, day, clock, raised_hour, read) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![a.key(), a.kind, a.id, a.subject, a.detail, a.value, a.severity as i64, day, clock, hour, read as i64],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Une alerte qui n'est plus valable disparaît du journal.
    pub fn resolve_alert(&self, row: i64, _hour: i64) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM alerts WHERE id = ?1", params![row])?;
        Ok(())
    }

    pub fn ignored_fields(&self) -> rusqlite::Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT id FROM ignored_fields ORDER BY id")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    pub fn set_ignored(&self, field: &str, ignored: bool) -> rusqlite::Result<()> {
        if ignored {
            self.conn.execute("INSERT OR IGNORE INTO ignored_fields(id) VALUES (?1)", params![field])?;
        } else {
            self.conn.execute("DELETE FROM ignored_fields WHERE id = ?1", params![field])?;
        }
        Ok(())
    }

    /// Seuils d'alerte personnalisés des usines : clé -> pourcentage. Une clé absente hérite du niveau au-dessus (usine, puis réglage global).
    pub fn prod_thresholds(&self) -> rusqlite::Result<std::collections::HashMap<String, f64>> {
        let mut st = self.conn.prepare("SELECT key, pct FROM prod_thresholds")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?;
        rows.collect()
    }

    /// `Some(pct)` fixe le seuil de `key` ; `None` le retire (retour à l'héritage).
    pub fn set_prod_threshold(&self, key: &str, pct: Option<f64>) -> rusqlite::Result<()> {
        match pct {
            Some(p) => self.conn.execute("INSERT OR REPLACE INTO prod_thresholds(key, pct) VALUES (?1, ?2)", params![key, p])?,
            None => self.conn.execute("DELETE FROM prod_thresholds WHERE key = ?1", params![key])?,
        };
        Ok(())
    }

    /// Mise en sourdine : l'alerte `key` ne revient pas avant `until_day` (jour de jeu).
    pub fn snooze(&self, key: &str, kind: &str, subject: &str, value: f64, until_day: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO snoozed(key, kind, subject, value, until_day) VALUES (?1,?2,?3,?4,?5)",
            params![key, kind, subject, value, until_day],
        )?;
        Ok(())
    }

    pub fn unsnooze(&self, key: &str) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM snoozed WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// Supprime les sourdines échues et renvoie celles qui restent (la plus proche de la fin d'abord).
    pub fn snoozed_active(&self, today: i64) -> rusqlite::Result<Vec<Snoozed>> {
        self.conn.execute("DELETE FROM snoozed WHERE until_day <= ?1", params![today])?;
        let mut st = self.conn.prepare("SELECT key, kind, subject, value, until_day FROM snoozed ORDER BY until_day, key")?;
        let rows = st.query_map([], |r| Ok(Snoozed { key: r.get(0)?, kind: r.get(1)?, subject: r.get(2)?, value: r.get(3)?, until_day: r.get(4)? }))?;
        rows.collect()
    }

    /// Un point par heure de jeu pour chaque stock suivi ; on garde 14 jours.
    pub fn record_levels(&self, hour: i64, levels: &std::collections::HashMap<String, f64>) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (key, level) in levels {
            tx.execute("INSERT OR REPLACE INTO levels(key, hour, level) VALUES (?1, ?2, ?3)", params![key, hour, level])?;
        }
        tx.execute("DELETE FROM levels WHERE hour < ?1", params![hour - 14 * 24])?;
        tx.commit()
    }

    pub fn levels_since(&self, from_hour: i64) -> rusqlite::Result<std::collections::HashMap<String, Vec<(f64, f64)>>> {
        let mut st = self.conn.prepare("SELECT key, hour, level FROM levels WHERE hour >= ?1 ORDER BY hour")?;
        let rows = st.query_map(params![from_hour], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as f64, r.get::<_, f64>(2)?)))?;
        let mut out: std::collections::HashMap<String, Vec<(f64, f64)>> = std::collections::HashMap::new();
        for r in rows {
            let (k, h, l) = r?;
            out.entry(k).or_default().push((h, l));
        }
        Ok(out)
    }

    pub fn mark_read(&self, row: i64) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE alerts SET read = 1 WHERE id = ?1", params![row])?;
        Ok(())
    }

    pub fn mark_all_read(&self) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE alerts SET read = 1 WHERE read = 0", [])?;
        Ok(())
    }

    pub fn journal(&self, limit: i64) -> rusqlite::Result<Vec<AlertRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, kind, obj_id, subject, detail, value, severity, day, clock, resolved_hour IS NOT NULL, read FROM alerts ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit], |r| {
            Ok(AlertRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                obj_id: r.get(2)?,
                subject: r.get(3)?,
                detail: r.get(4)?,
                value: r.get(5)?,
                severity: r.get(6)?,
                day: r.get(7)?,
                clock: r.get(8)?,
                resolved: r.get::<_, i64>(9)? != 0,
                read: r.get::<_, i64>(10)? != 0,
            })
        })?;
        rows.collect()
    }

    pub fn unread_count(&self) -> rusqlite::Result<usize> {
        self.conn.query_row("SELECT COUNT(*) FROM alerts WHERE read = 0", [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
    }

    /// Stock total (toutes sources) de chaque produit à cette heure de jeu.
    pub fn record_stock(&self, hour: i64, totals: &std::collections::HashMap<String, f64>) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (fill, liters) in totals {
            tx.execute("INSERT OR REPLACE INTO stock(hour, fill, liters) VALUES (?1, ?2, ?3)", params![hour, fill, liters])?;
        }
        tx.commit()
    }

    pub fn stock_since(&self, from_hour: i64) -> rusqlite::Result<std::collections::HashMap<String, Vec<(f64, f64)>>> {
        let mut st = self.conn.prepare("SELECT fill, hour, liters FROM stock WHERE hour >= ?1 ORDER BY hour")?;
        let rows = st.query_map(params![from_hour], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as f64, r.get::<_, f64>(2)?)))?;
        let mut out: std::collections::HashMap<String, Vec<(f64, f64)>> = std::collections::HashMap::new();
        for r in rows {
            let (fill, hour, liters) = r?;
            out.entry(fill).or_default().push((hour, liters));
        }
        Ok(out)
    }

    /// Ajoute des mesures de consommation (L/h) : somme et nombre par machine.
    pub fn add_fuel(&self, acc: &std::collections::HashMap<String, (f64, u64)>) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (id, (sum, n)) in acc {
            tx.execute("INSERT INTO fuel(id, sum, n) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET sum = sum + excluded.sum, n = n + excluded.n", params![id, sum, *n as i64])?;
        }
        tx.commit()
    }

    pub fn fuel_all(&self) -> rusqlite::Result<std::collections::HashMap<String, (f64, u64)>> {
        let mut st = self.conn.prepare("SELECT id, sum, n FROM fuel")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, f64>(1)?, r.get::<_, i64>(2)? as u64))))?;
        rows.collect()
    }

    pub fn money_since(&self, from_hour: i64) -> rusqlite::Result<Vec<(f64, f64)>> {
        let mut st = self.conn.prepare("SELECT hour, amount FROM money WHERE hour >= ?1 ORDER BY hour")?;
        let rows = st.query_map(params![from_hour], |r| Ok((r.get::<_, i64>(0)? as f64, r.get::<_, f64>(1)?)))?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_thresholds_roundtrip() {
        let dir = std::env::temp_dir().join(format!("almanach_thr_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let h = History::open_at(&dir.join("t.sqlite")).unwrap();
        assert!(h.prod_thresholds().unwrap().is_empty());
        h.set_prod_threshold("site:A:in", Some(8.0)).unwrap();
        h.set_prod_threshold("in:A:MILK", Some(25.0)).unwrap();
        h.set_prod_threshold("in:A:MILK", Some(30.0)).unwrap();
        let m = h.prod_thresholds().unwrap();
        assert_eq!((m.len(), m["site:A:in"], m["in:A:MILK"]), (2, 8.0, 30.0));
        // l'héritage = la ligne disparaît ; retirer ce qui n'existe pas ne fait rien
        h.set_prod_threshold("in:A:MILK", None).unwrap();
        h.set_prod_threshold("in:A:MILK", None).unwrap();
        assert_eq!(h.prod_thresholds().unwrap().keys().collect::<Vec<_>>(), vec!["site:A:in"]);
        // la base se rouvre avec les seuils (une base par sauvegarde)
        drop(h);
        assert_eq!(History::open_at(&dir.join("t.sqlite")).unwrap().prod_thresholds().unwrap()["site:A:in"], 8.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn money_roundtrip_and_replace() {
        let dir = std::env::temp_dir().join(format!("almanach_test_{}", std::process::id()));
        let h = History::open_at(&dir.join("t.sqlite")).unwrap();
        h.record_money(100, 1000.0).unwrap();
        h.record_money(100, 1500.0).unwrap(); // même heure : remplacée
        h.record_money(101, 1600.0).unwrap();
        assert_eq!(h.money_since(0).unwrap(), vec![(100.0, 1500.0), (101.0, 1600.0)]);
        assert_eq!(h.money_since(101).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn journal_lifecycle() {
        let dir = std::env::temp_dir().join(format!("almanach_test_j_{}", std::process::id()));
        let h = History::open_at(&dir.join("j.sqlite")).unwrap();
        let a = crate::alerts::Alert { severity: crate::alerts::Severity::Warn, kind: "ph".into(), id: "115".into(), subject: "115".into(), value: 6.03, detail: "Luzerne".into() };
        let row = h.insert_alert(&a, 165, "18:30", 3960, false).unwrap();
        assert_eq!(h.open_alerts().unwrap().get("ph:115"), Some(&row));
        assert_eq!(h.unread_count().unwrap(), 1);
        h.mark_read(row).unwrap();
        assert_eq!(h.unread_count().unwrap(), 0);
        let j = h.journal(10).unwrap();
        assert_eq!(j.len(), 1);
        assert!(j[0].read && j[0].clock == "18:30");
        let mut fuel = std::collections::HashMap::new();
        fuel.insert("v1".to_string(), (30.0, 3u64));
        h.add_fuel(&fuel).unwrap();
        h.add_fuel(&fuel).unwrap();
        assert_eq!(h.fuel_all().unwrap()["v1"], (60.0, 6));
        let mut tot = std::collections::HashMap::new();
        tot.insert("WHEAT".to_string(), 1000.0);
        h.record_stock(10, &tot).unwrap();
        tot.insert("WHEAT".to_string(), 1500.0);
        h.record_stock(11, &tot).unwrap();
        assert_eq!(h.stock_since(0).unwrap()["WHEAT"], vec![(10.0, 1000.0), (11.0, 1500.0)]);
        // prix : un point par heure et par produit, 60 jours gardés
        let mut pr = std::collections::HashMap::new();
        pr.insert("WHEAT".to_string(), 0.50);
        h.record_prices(200, &pr).unwrap();
        pr.insert("WHEAT".to_string(), 0.55);
        h.record_prices(201, &pr).unwrap();
        assert_eq!(h.prices_since(0).unwrap()["WHEAT"], vec![(200.0, 0.50), (201.0, 0.55)]);
        h.record_prices(201 + 61 * 24, &pr).unwrap();
        assert_eq!(h.prices_since(0).unwrap()["WHEAT"].len(), 1);
        // niveaux d'usine : un point par heure, 14 jours gardés
        let mut lv = std::collections::HashMap::new();
        lv.insert("in:BGA:SILAGE".to_string(), 25000.0);
        h.record_levels(100, &lv).unwrap();
        lv.insert("in:BGA:SILAGE".to_string(), 24000.0);
        h.record_levels(101, &lv).unwrap();
        assert_eq!(h.levels_since(0).unwrap()["in:BGA:SILAGE"], vec![(100.0, 25000.0), (101.0, 24000.0)]);
        h.record_levels(100 + 15 * 24, &lv).unwrap();
        assert_eq!(h.levels_since(0).unwrap()["in:BGA:SILAGE"].len(), 1);
        // sourdine : active jusqu'au jour dit, supprimée ensuite, levée à la demande
        h.snooze("prodin:raisinEtape2:BARREL", "prodin", "Jus · Tonneau", 5.0, 200).unwrap();
        h.snooze("fuel:7", "fuel", "Tracteur", 10.0, 300).unwrap();
        let sn = h.snoozed_active(150).unwrap();
        assert_eq!(sn.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), vec!["prodin:raisinEtape2:BARREL", "fuel:7"]);
        assert_eq!(h.snoozed_active(200).unwrap().len(), 1);
        h.unsnooze("fuel:7").unwrap();
        assert!(h.snoozed_active(0).unwrap().is_empty());
        h.set_ignored("136", true).unwrap();
        h.set_ignored("136", true).unwrap();
        assert_eq!(h.ignored_fields().unwrap(), vec!["136".to_string()]);
        h.set_ignored("136", false).unwrap();
        assert!(h.ignored_fields().unwrap().is_empty());
        // plus valable -> disparaît du journal
        h.resolve_alert(row, 3970).unwrap();
        assert!(h.open_alerts().unwrap().is_empty());
        assert!(h.journal(10).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn key_is_file_safe() {
        assert_eq!(save_key("Le Mechet", 4), "Le_Mechet_4");
    }
}
