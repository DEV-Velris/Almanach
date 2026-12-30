//! Noms des produits du jeu quand on lit une sauvegarde sans le mod. Les siens sont dans une archive illisible : ce sont nos
//! traductions, et le jeu peut dire autrement. Ceux d'une carte ou d'un mod viennent de ses fichiers (`Catalog::product_names`).
use crate::i18n::tr;
use crate::save::clean;
use crate::settings::Lang;

const PRODUCTS: &[(&str, &str)] = &[
    ("MILK", "animals.product.milk"),
    ("BUFFALOMILK", "animals.product.buffalo_milk"),
    ("GOATMILK", "animals.product.goat_milk"),
    ("MANURE", "animals.product.manure"),
    ("LIQUIDMANURE", "animals.product.slurry"),
    ("FORAGE", "animals.food.forage"),
    ("SILAGE", "animals.food.silage"),
    ("DRYGRASS_WINDROW", "animals.food.hay"),
    ("GRASS_WINDROW", "animals.food.grass"),
    ("PIGFOOD", "animals.product.pig_food"),
    ("WHEAT", "animals.product.wheat"),
    ("BARLEY", "animals.product.barley"),
    ("OAT", "animals.product.oat"),
    ("MAIZE", "animals.product.maize"),
    ("SORGHUM", "animals.product.sorghum"),
    ("SOYBEAN", "animals.product.soybean"),
    ("CANOLA", "animals.product.canola"),
    ("SUNFLOWER", "animals.product.sunflower"),
    ("POTATO", "animals.product.potato"),
    ("SUGARBEET", "animals.product.sugar_beet"),
    ("SUGARBEET_CUT", "animals.product.sugar_beet_cut"),
    ("CARROT", "animals.product.carrot"),
    ("PARSNIP", "animals.product.parsnip"),
    ("BEETROOT", "animals.product.beetroot"),
    ("COTTON", "product.cotton"),
    ("RICELONGGRAIN", "product.rice_long"),
    ("RICE", "product.rice"),
    ("GREENBEAN", "product.green_bean"),
    ("PEA", "product.pea"),
    ("SPINACH", "product.spinach"),
    ("SUGARCANE", "product.sugar_cane"),
    ("WOOD", "product.wood"),
    ("WOODCHIPS", "product.wood_chips"),
    ("STRAW", "product.straw"),
    ("GRAPE", "product.grape"),
    ("OLIVE", "product.olive"),
    ("WOOL", "product.wool"),
    ("EGG", "product.egg"),
    ("LIQUIDSEEDTREATMENT", "product.seed_treatment"),
    ("HONEY", "product.honey"),
    ("LETTUCE", "product.lettuce"),
    ("TOMATO", "product.tomato"),
    ("STRAWBERRY", "product.strawberry"),
    ("SPRING_ONION", "product.spring_onion"),
    ("NAPACABBAGE", "product.napa_cabbage"),
    ("CHILLI", "product.chilli"),
    ("GARLIC", "product.garlic"),
    ("ENOKI", "product.enoki"),
    ("OYSTER", "product.oyster"),
    ("BOARDS", "product.boards"),
    ("PLANKS", "product.planks"),
    ("WOODBEAM", "product.wood_beam"),
    ("PREFABWALL", "product.prefab_wall"),
    ("FLOUR", "product.flour"),
    ("RICEFLOUR", "product.rice_flour"),
    ("BREAD", "product.bread"),
    ("CAKE", "product.cake"),
    ("MILK_BOTTLED", "product.milk_bottled"),
    ("GOATMILK_BOTTLED", "product.goat_milk_bottled"),
    ("BUFFALOMILK_BOTTLED", "product.buffalo_milk_bottled"),
    ("BUTTER", "product.butter"),
    ("CHEESE", "product.cheese"),
    ("BUFFALOMOZZARELLA", "product.buffalo_mozzarella"),
    ("GOATCHEESE", "product.goat_cheese"),
    ("CHOCOLATE", "product.chocolate"),
    ("POTATOCHIPS", "product.potato_chips"),
    ("RICEROLLS", "product.rice_rolls"),
    ("FERMENTEDNAPACABBAGE", "product.kimchi"),
    ("PRESERVEDCARROTS", "product.canned_carrots"),
    ("PRESERVEDPARSNIP", "product.canned_parsnips"),
    ("PRESERVEDBEETROOT", "product.canned_beetroot"),
    ("NOODLESOUP", "product.noodle_soup"),
    ("SOUPCANSMIXED", "product.soup_mixed"),
    ("SOUPCANSCARROTS", "product.soup_carrot"),
    ("SOUPCANSPARSNIP", "product.soup_parsnip"),
    ("SOUPCANSBEETROOT", "product.soup_beetroot"),
    ("SOUPCANSPOTATO", "product.soup_potato"),
    ("FABRIC", "product.fabric"),
    ("CLOTHES", "product.clothes"),
    ("SUGAR", "product.sugar"),
    ("CEREAL", "product.cereal"),
    ("FURNITURE", "product.furniture"),
    ("CARTONROLL", "product.carton_roll"),
    ("PAPERROLL", "product.paper_roll"),
    ("PIANO", "product.piano"),
    ("WAGON", "product.wagon"),
    ("TOYTRACTOR", "product.toy_tractor"),
    ("SUNFLOWER_OIL", "product.sunflower_oil"),
    ("CANOLA_OIL", "product.canola_oil"),
    ("OLIVE_OIL", "product.olive_oil"),
    ("RICE_OIL", "product.rice_oil"),
    ("RAISINS", "product.raisins"),
    ("GRAPEJUICE", "product.grape_juice"),
    ("CEMENT", "product.cement"),
    ("BARREL", "product.barrel"),
    ("BATHTUB", "product.bathtub"),
    ("BUCKET", "product.bucket"),
    ("ROOFPLATES", "product.roof_plates"),
    ("ROPE", "product.rope"),
    ("CANNED_PEAS", "product.canned_peas"),
    ("CEMENTBRICKS", "product.cement_bricks"),
    ("SPINACH_BAGS", "product.spinach_bags"),
    ("JARRED_GREENBEAN", "product.jarred_green_beans"),
    ("RICE_BAGS", "product.rice_bags"),
    ("RICE_BOXES", "product.rice_boxes"),
    ("SEEDS", "product.seeds"),
    ("STONE", "product.stone"),
    ("DIGESTATE", "product.digestate"),
    ("FORAGE_MIXING", "product.forage_mixing"),
    ("WATER", "product.water"),
    ("CHAFF", "product.chaff"),
    ("TREESAPLINGS", "product.tree_saplings"),
    ("POPLAR", "product.poplar"),
    ("DIESEL", "product.diesel"),
    ("DEF", "product.def"),
    ("ELECTRICCHARGE", "product.electricity"),
    ("METHANE", "product.methane"),
    ("SNOW", "product.snow"),
    ("ROADSALT", "product.road_salt"),
    ("BALE_WRAP", "product.bale_wrap"),
    ("BALE_NET", "product.bale_net"),
    ("BALE_TWINE", "product.bale_twine"),
    ("RICESAPLINGS", "product.rice_saplings"),
    ("FERTILIZER", "product.fertilizer"),
    ("LIQUIDFERTILIZER", "product.liquid_fertilizer"),
    ("LIME", "product.lime"),
    ("HERBICIDE", "product.herbicide"),
    ("SILAGE_ADDITIVE", "product.silage_additive"),
    ("MINERAL_FEED", "product.mineral_feed"),
    ("OILSEEDRADISH", "product.oilseed_radish"),
];

/// Clés de texte du jeu (`fillType_…`) qui ne sont pas le nom du produit, sans tenir compte de la casse ni des « _ ».
const ALIASES: &[(&str, &str)] = &[
    ("CARROTS", "CARROT"),
    ("GRASS", "GRASS_WINDROW"),
    ("DRYGRASS", "DRYGRASS_WINDROW"),
    ("SEEDTREATINGLIQUID", "LIQUIDSEEDTREATMENT"),
    ("PRESERVEDFOODCARROTS", "PRESERVEDCARROTS"),
    ("PRESERVEDFOODPARSNIP", "PRESERVEDPARSNIP"),
    ("PRESERVEDFOODBEETROOT", "PRESERVEDBEETROOT"),
    ("CEMENTBAGS", "CEMENT"),
    ("CEMENTBRICK", "CEMENTBRICKS"),
    ("ROOFPLATE", "ROOFPLATES"),
    ("CANNEDPEA", "CANNED_PEAS"),
    ("SPINACHBAG", "SPINACH_BAGS"),
    ("RICEBAG", "RICE_BAGS"),
    ("RICEBOX", "RICE_BOXES"),
    ("OILRADISH", "OILSEEDRADISH"),
];

fn known(lang: Lang, product: &str) -> Option<&'static str> {
    PRODUCTS.iter().find(|(p, _)| *p == product).map(|(_, key)| tr(lang, key))
}

/// Le nom d'un produit ; inconnu, sa clé rendue lisible (« TRUC_BIZARRE » -> « Truc bizarre »).
pub fn name(lang: Lang, product: &str) -> String {
    if let Some(known) = known(lang, product) {
        return known.to_string();
    }
    let words = clean(product).replace('_', " ").to_lowercase();
    let mut c = words.chars();
    c.next().map(|first| first.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Le nom d'une culture : celui de son produit, sauf l'herbe, dont le produit est l'herbe coupée.
pub fn crop_name(lang: Lang, crop: &str) -> String {
    match crop {
        "GRASS" | "MEADOW" => tr(lang, "product.grass").to_string(),
        _ => name(lang, crop),
    }
}

/// Le texte du jeu `$l10n_fillType_…` : `key` est la clé entière, « fillType_sunflowerOil ».
pub fn game_text(lang: Lang, key: &str) -> Option<&'static str> {
    let plain = |t: &str| t.replace('_', "").to_uppercase();
    let wanted = plain(key.strip_prefix("fillType_")?);
    match ALIASES.iter().find(|(alias, _)| *alias == wanted) {
        Some((_, product)) => known(lang, product),
        None => PRODUCTS.iter().find(|(p, _)| plain(p) == wanted).map(|(_, key)| tr(lang, key)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_have_a_name_in_every_language() {
        for lang in Lang::ALL {
            for (product, _) in PRODUCTS {
                assert!(name(lang, product).len() > 1 && name(lang, product) != "?", "{product}");
            }
            for (alias, product) in ALIASES {
                assert_eq!(game_text(lang, &format!("fillType_{alias}")), known(lang, product), "{alias}");
                assert!(known(lang, product).is_some(), "{product}");
            }
        }
        assert_eq!((name(Lang::Fr, "FLOUR").as_str(), name(Lang::Fr, "TRUC_BIZARRE").as_str(), name(Lang::Fr, "").as_str()), ("Farine", "Truc bizarre", ""));
        assert_eq!((game_text(Lang::Fr, "fillType_sunflowerOil"), game_text(Lang::En, "fillType_milk_bottled")), (Some("Huile de tournesol"), Some("Bottled milk")));
        assert_eq!((game_text(Lang::Fr, "fillType_inconnu"), game_text(Lang::Fr, "shopItem_bakery")), (None, None));
    }
}
