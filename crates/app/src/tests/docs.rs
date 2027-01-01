//! The effects reference and the shortcuts list of `docs/` come from the program, so they cannot drift.
//! To write them again: `ACTUALIZAR_DOCS=1 cargo test -p ve-app docs`.
use crate::{
    i18n::{number, t},
    shortcuts::{Command, Group, Keymap},
    widgets::param::Spec,
};
use std::{fmt::Write, path::Path};
use ve_core::{
    BlendMode, TextAnimation, TransitionKind,
    effects::{self, Category, EffectDef, ParamKind},
};

/// What each effect is for.
fn purpose(id: &str) -> &'static str {
    match id {
        "basic" => "Lo primero que se toca en cualquier toma: luz, contraste y color general.",
        "curves" => {
            "Control fino de la luz y de cada color, punto por punto. Una «S» suave en *Luz* da más contraste."
        }
        "wheels" => {
            "Tiñe por separado sombras, medios y luces. Sombras azuladas con luces cálidas es el aspecto clásico de cine."
        }
        "hsl" => "Cambia un solo color sin tocar los demás: cielo más azul, hierba menos amarilla.",
        "lut" => {
            "Aplica un estilo guardado en un archivo `.cube`, como los que venden o regalan para otros editores."
        }
        "black_white" => "Quita el color, del todo o en parte.",
        "duotone" => "Convierte la imagen en una mezcla de dos colores.",
        "invert" => "Invierte los colores, como un negativo de foto.",
        "blur" => {
            "Desenfoca. En una copia del clip recortada con una máscara sirve para tapar una cara o una matrícula."
        }
        "sharpen" => "Marca los bordes. En exceso se nota.",
        "vignette" => {
            "Oscurece las esquinas (o las aclara, con cantidad negativa) para llevar la mirada al centro."
        }
        "grain" => "Añade grano, distinto en cada cuadro, como en una película.",
        "glow" => "Las zonas muy claras desprenden luz alrededor.",
        "pixelate" => "Convierte la imagen en cuadros grandes.",
        "chromatic" => "Separa rojo y azul en los bordes, como una lente barata o un fallo de señal.",
        "mirror" => "Refleja media imagen en la otra media.",
        "chroma_key" => {
            "Hace transparente un color de fondo. Elige el color, sube la tolerancia hasta que desaparezca y ajusta la suavidad en el borde."
        }
        "round_corners" => "Redondea las esquinas del clip y le pone un marco si quieres.",
        "drop_shadow" => "Sombra detrás del clip o del texto.",
        "eq" => {
            "Sube o baja graves, medios y agudos. En voces, quitar graves por debajo de 80 Hz limpia casi siempre."
        }
        "compressor" => {
            "Iguala las partes fuertes y flojas. Con *Bajar con* y la pista de la voz, la música se aparta cuando alguien habla."
        }
        "gate" => "Silencia la pista cuando no suena nada importante: quita el ruido de fondo entre frases.",
        "limiter" => "Impide que el sonido pase de un techo. Ponlo al final, en la mezcla.",
        "reverb" => "Pone el sonido en una sala, pequeña o enorme.",
        "delay" => "Repite el sonido.",
        "pitch" => "Hace la voz o la música más grave o más aguda sin cambiar su duración.",
        _ => "",
    }
}

fn row(out: &mut String, name: &str, kind: &ParamKind) {
    let (range, start) = match kind {
        ParamKind::Float { min, max, default, .. } => {
            let s = Spec::of_effect(name, kind).unwrap();
            (format!("{} a {}", s.text(*min), s.text(*max)), s.text(*default))
        }
        ParamKind::Color { .. } => ("un color".into(), "—".into()),
        ParamKind::Wheel => ("rueda de color y brillo".into(), "neutro".into()),
        ParamKind::Bool { default } => ("sí o no".into(), if *default { "sí" } else { "no" }.into()),
        ParamKind::Choice { .. } => ("lista".into(), "—".into()),
        ParamKind::Curve => ("curva".into(), "recta".into()),
        ParamKind::File { extensions } => (
            format!(
                "archivo {}",
                extensions.iter().map(|e| format!("`.{e}`")).collect::<Vec<_>>().join(", ")
            ),
            "ninguno".into(),
        ),
        ParamKind::Track => ("otra pista".into(), "ninguna".into()),
    };
    writeln!(out, "| {name} | {range} | {start} |").unwrap();
}

fn effect(out: &mut String, d: &EffectDef) {
    writeln!(out, "### {}\n\n{}\n", t(&format!("fx.{}", d.id)), purpose(d.id)).unwrap();
    writeln!(out, "| Ajuste | Valores | Al empezar |\n|---|---|---|").unwrap();
    if d.id == "hsl" {
        for k in ["hue", "saturation", "lightness"] {
            row(out, t(&format!("hsl.{k}")), &d.params[0].kind);
        }
        writeln!(out, "\nLos tres ajustes existen para cada uno de estos {} colores: rojo, naranja, amarillo, verde, cian, azul, morado y magenta.", d.params.len() / 3).unwrap();
    } else {
        for p in &d.params {
            row(out, t(&format!("fx.{}.{}", d.id, p.id)), &p.kind);
        }
    }
    out.push('\n');
}

fn effects_doc() -> String {
    let mut o = format!(
        "# Efectos, transiciones y mezclas\n\n<!-- Generado desde el programa: no lo edites a mano (crates/app/src/tests/docs.rs). -->\n\nHay {} efectos de imagen y {} de sonido. Todos se pueden apagar con el ojo, reordenar y copiar a otros clips.\nCasi todos los ajustes numéricos y los colores se pueden animar con **puntos clave**: pulsa el rombo ◇ que tienen al lado.\nDoble clic en un ajuste lo devuelve a su valor inicial.\n\n",
        effects::video_effects().count(),
        effects::audio_effects().count()
    );
    for (c, title) in [
        (Category::Basic, None),
        (Category::Color, Some("Color")),
        (Category::Filter, Some("Filtros")),
        (Category::Composite, Some("Composición")),
        (Category::Audio, Some("Sonido")),
    ] {
        // The basic correction opens the colour list.
        if c == Category::Basic {
            writeln!(o, "## Color\n").unwrap();
        } else if let Some(x) = title.filter(|x| *x != "Color") {
            writeln!(o, "## {x}\n").unwrap();
        }
        for d in effects::registry().iter().filter(|d| d.category == c) {
            effect(&mut o, d);
        }
    }
    let list = |o: &mut String, title: &str, intro: &str, names: Vec<String>| {
        writeln!(
            o,
            "## {title}\n\n{intro}\n\n{}\n",
            names.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n")
        )
        .unwrap()
    };
    list(
        &mut o,
        "Transiciones",
        "Se arrastran al corte entre dos clips, o al principio o final de uno suelto.",
        TransitionKind::ALL.iter().map(|k| t(&format!("transition.{k:?}")).into()).collect(),
    );
    list(
        &mut o,
        "Modos de mezcla",
        "Cómo se junta un clip con lo que tiene debajo. Se eligen en **Mezcla**, a la derecha.",
        BlendMode::ALL.iter().map(|k| t(&format!("blend.{k:?}")).into()).collect(),
    );
    list(
        &mut o,
        "Animaciones de texto",
        "Para la entrada y la salida de un título.",
        TextAnimation::ALL.iter().map(|k| t(&format!("anim.{k:?}")).into()).collect(),
    );
    o.truncate(o.trim_end().len());
    o.push('\n');
    o
}

fn keys_doc() -> String {
    let map = Keymap::default();
    let mut o = String::from(
        "# Atajos de teclado\n\n<!-- Generado desde el programa: no lo edites a mano (crates/app/src/tests/docs.rs). -->\n\nEn Mac, `Ctrl` es `⌘`. Dentro del programa se ven con `?` y ahí mismo se cambian con **Cambiar atajos**.\n",
    );
    for g in [Group::Play, Group::Edit, Group::Timeline, Group::File] {
        writeln!(o, "\n## {}\n\n| Acción | Tecla |\n|---|---|", g.name()).unwrap();
        for c in Command::ALL.iter().filter(|c| c.group() == g) {
            writeln!(o, "| {} | {} |", c.name(), map.text(*c)).unwrap();
        }
    }
    o
}

#[test]
fn docs_are_up_to_date() {
    assert!(effects::registry().iter().all(|d| !purpose(d.id).is_empty()), "an effect has no explanation");
    assert_eq!(number(1.5, 1), "1,5");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let write = std::env::var_os("ACTUALIZAR_DOCS").is_some();
    // The list shows the keys of a PC; on a Mac the same test only looks at the effects.
    let docs = [("EFECTOS.md", effects_doc())]
        .into_iter()
        .chain((!cfg!(target_os = "macos")).then(|| ("ATAJOS.md", keys_doc())));
    for (name, text) in docs {
        let p = dir.join(name);
        if write {
            std::fs::write(&p, &text).unwrap();
        }
        assert!(
            std::fs::read_to_string(&p).unwrap_or_default().replace('\r', "") == text,
            "docs/{name} is old: ACTUALIZAR_DOCS=1 cargo test -p ve-app docs"
        );
    }
}
