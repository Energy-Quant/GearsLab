//! On-demand help shown in the GearLab settings form.
use crate::i18n::Lang;
use crate::spur::{tr, trf};
use crate::workflow;
use serde_json::{Value, json};

pub(super) fn attachment_fields(entry: &str, values: &Value, patch: &mut Value) {
    let Some(limit) = workflow::seat_limit(entry) else {
        return;
    };
    let attached = workflow::attached(values);
    let joining = values["join_selected"] == true;
    patch["seat_picks"]["visible"] = json!(attached);
    patch["join_selected"]["visible"] = json!(attached);
    // Hide the picker in presentation only so a caller's explicit target
    // still reaches input validation.
    patch["join_target"]["visible"] = json!(attached && joining);
    if !attached {
        return;
    }

    if patch["seat_picks"].get("hint").is_none() {
        let advice = match entry {
            "rack-pinion" => tr(
                "Упор задаёт положение шестерни вдоль её вала.",
                "The seat sets the pinion position along its shaft.",
            ),
            "planetary-draft" | "cycloidal-draft" => tr(
                "Упор задаёт положение вдоль общей оси.",
                "The seat sets the position along the common axis.",
            ),
            _ => tr(
                "Можно задать упор только на одном из двух валов. Положение на другом валу проверяется при построении.",
                "You can pick a seat on either shaft alone. The layout on the other shaft is checked during the build.",
            ),
        };
        let hint = match workflow::seat_count(values, limit) {
            Ok(count) => trf!(
                "{count}/{limit}. {advice} Сначала выберите цилиндр в поле баз, затем уступ или торец здесь. Ошибка выбора? Очистите список упоров.",
                "{count}/{limit}. {advice} Pick the cylinder in the axis field first, then its shoulder or end here. Clear the seat list to correct a pick."
            ),
            Err(crate::PluginError::InvalidInput(problem)) => problem.reason,
            Err(_) => unreachable!("seat count checks the form input only"),
        };
        patch["seat_picks"]["hint"] = json!(hint);
    }
    if joining && patch["join_target"].get("hint").is_none() {
        patch["join_target"]["hint"] = json!(join_hint(entry, values));
    }
}

fn join_hint(entry: &str, values: &Value) -> String {
    let Some(body) = values["join_target"][0]["body"].as_str() else {
        return tr(
            "Выберите одну грань существующего вала. Объединение создаёт тело для изготовления без подвижной сборки.",
            "Pick one face on an existing shaft. Joining produces a manufacturing solid without movable assembly constraints.",
        ).into();
    };
    let snapshot = values["attachment_binding"]
        .as_str()
        .and_then(|binding| serde_json::from_str::<Value>(binding).ok());
    let axes = values["attachment_picks"]
        .as_array()
        .filter(|picks| !picks.is_empty())
        .or_else(|| snapshot.as_ref()?.get("picks")?.as_array());
    let mut matching = axes
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, pick)| (pick["body"] == body).then_some(index));
    let axis_index = matching.next().filter(|_| matching.next().is_none());
    let role = match (entry, axis_index) {
        ("spur" | "bevel-family" | "rack-pinion", Some(0)) => tr("вал шестерни", "pinion shaft"),
        ("worm-family", Some(0)) => tr("вал червяка", "worm shaft"),
        ("spur" | "bevel-family" | "worm-family", Some(1)) => tr("вал колеса", "wheel shaft"),
        ("planetary-draft" | "cycloidal-draft", Some(0)) => tr("общая ось", "common axis"),
        _ => tr(
            "роль определяется при проверке",
            "role checked during validation",
        ),
    };
    trf!(
        "Выбран «{body}» ({role}). Чтобы заменить тело, выберите на нём грань.",
        "Selected ‘{body}’ ({role}). To replace the target, pick a face on the intended shaft."
    )
}

pub(crate) fn topic(id: &str, lang: Lang) -> &'static str {
    let (ru, en) = match id {
        "cylindrical" => (
            "Для отдельных деталей попробуйте прямозубую пару 24/48 при модуле 2 мм: отношение 2, межосевое 72 мм. Для установки выберите вал шестерни и параллельный вал колеса. «По выбранным валам (автомодуль)» измеряет межосевое и подбирает модуль из выбранного ряда. Вариант «Свой» фиксирует введённый модуль.",
            "For separate parts, try a 24/48 spur pair at module 2 mm: ratio 2, centre distance 72 mm. To attach, pick the pinion shaft and then the parallel wheel shaft. By selected shafts (auto module) measures the centre distance and searches the selected module series. Custom fixes the module you enter.",
        ),
        "bevel" => (
            "Для пересекающихся валов начните с пары 20/40, внешнего модуля 3 мм и угла 90°. Для гипоида выберите гипоидную форму и задайте смещение со знаком. При ошибке привязки сверьте угол, расстояние и сторону смещения; если малый торец близок к вершине конуса, уменьшите ширину венца. Для обоих колёс толщина материала под впадиной — отдельный размер от толщины зуба и ширины венца, минимум 3 мм или 3,5 среднего нормального модуля, если это больше (в модели гипоида берётся больший средний торцовый модуль).",
            "For intersecting shafts, start with 20/40 teeth, an outer module of 3 mm and a 90° shaft angle. For hypoid shafts, choose the hypoid form and set the signed offset. If attachment fails, check angle, distance and offset side. Reduce face width if the small end approaches the cone apex. On both members, stock below the tooth root is a separate dimension from tooth thickness and face width, with a minimum of 3 mm or 3.5 times the mean normal module, whichever is larger (model hypoids use the larger mean transverse module).",
        ),
        "worm" => (
            "Для пары ZA попробуйте 2 захода, 30 зубьев, осевой модуль 3 мм и делительный диаметр червяка 44 мм: отношение 15, межосевое 67 мм. В привязке сначала укажите вал червяка. Если огибающая выходит за рабочий венец, уменьшите ширину венца и проверьте длину нарезки.",
            "Try a ZA pair with 2 starts, 30 wheel teeth, a 3 mm axial module and a 44 mm worm pitch diameter: ratio 15, centre distance 67 mm. When attaching, pick the worm shaft first. If the generated envelope runs off the face, reduce wheel face width and check the threaded length.",
        ),
        "planetary" => (
            "Для неподвижной короны начните с 24 зубьев солнца, 24 у сателлита и 3 сателлитов: у короны 72 зуба, редукция 4. При привязке выбирайте общую ось солнца и короны. Если фазировка не сходится, подберите число сателлитов так, чтобы (zₛ + zᵣ)/N было целым, и проверьте зазор между ними.",
            "With a fixed ring, start with 24 sun teeth, 24 planet teeth and 3 planets: the ring has 72 teeth and the reduction is 4. Attach on the common sun and ring axis. If phasing fails, choose a planet count N that divides zₛ + zᵣ, then check clearance between planets.",
        ),
        "cycloidal" => (
            "Начните с 12 цевок, радиуса их центров 35 мм и эксцентриситета 1,5 мм: редукция 11. Выберите отдельные цевки или кольцевой корпус. При привязке укажите общую ось входа и выхода. Если отверстия пересекаются, уменьшите число или радиус выходных пальцев и снова проверьте перемычки.",
            "Start with 12 stator pins on a 35 mm radius and a 1.5 mm eccentricity for a reduction of 11. Choose separate pins or a one-piece ring. Attach on the common input and output axis. If disc holes overlap, reduce the number or radius of the output pins and recheck the webs.",
        ),
        "rack" => (
            "Шестерня с 20 зубьями и модулем 2 мм даёт делительный радиус 20 мм и ход около 125,7 мм за оборот. В привязке укажите ось шестерни, затем направляющую на делительном радиусе. Если рабочего хода мало, добавьте зубья рейки и оставьте запас на зацепление у торцов.",
            "A 20-tooth pinion at module 2 mm has a 20 mm pitch radius and travels about 125.7 mm per turn. Pick the pinion axis followed by the guide at the pitch radius. For more usable travel, add rack teeth and check engagement at both ends.",
        ),
        "axes" => (
            "Выберите две параллельные базы валов и откройте «По осям модели». Например, для 72 мм начните с пары 24/48 при модуле 2 мм. «Рассчитать» переносит измерение в форму, «Установить» привязывает пару к опорам. Если измерение не получается, проверьте параллельность и выберите две разные оси.",
            "Pick two parallel shaft references and open From model axes. At 72 mm, try a 24/48 spur pair at module 2 mm. Calculate transfers the measured distance. Attach fits the pair to the supports. If measurement fails, check parallelism and pick two distinct axes.",
        ),
        "playback" => (
            "Постройте привязанную передачу и нажмите «Открыть плеер». Без настольного помощника в Motion Study откройте GearLab motion и нажмите Play. Если исследования нет, откройте документ с привязанной сборкой или создайте её в режиме привязки.",
            "Build in Attach to model mode and select Open player. Without the desktop helper, open GearLab motion in Motion Study and press Play. If the study is missing, open a document with an attached build or build in Attach to model mode.",
        ),
        "bindings" => (
            "Выберите «Привязать к модели». Для цилиндрической пары укажите цилиндр вала шестерни, затем цилиндр вала колеса. Отдельно можно выбрать торец или уступ как осевой упор. Чтобы изготовить одну деталь с валом, включите объединение и выберите одну грань нужного вала. Предпросмотр проверяет ввод, а «Применить» строит и проверяет единое тело. Выключите объединение, чтобы построить подвижную сборку по тем же базам.",
            "Choose Attach to model. For a cylindrical pair, pick the pinion cylinder followed by the wheel cylinder. Use the separate seat field for an optional end or shoulder. To manufacture a gear and shaft together, turn on joining and pick a face on one shaft. Preview checks the inputs. Apply builds and verifies the single solid. Switch joining off to build the movable assembly using the same references.",
        ),
        _ => (
            "Откройте семейство в GearLab. «Отдельные детали» строит независимые тела, «Привязать к модели» устанавливает детали на выбранные опоры. Для первой проверки попробуйте прямозубую пару 24/48 с модулем 2 мм. При ошибке сверьте размеры и откройте тему семейства в справке.",
            "Open a family from GearLab. Separate parts builds independent bodies. Attach to model fits the gears to your supports. For a first check, try a 24/48 spur pair at module 2 mm. If a build fails, check the dimensions and open its family topic here.",
        ),
    };
    match lang {
        Lang::Ru => ru,
        Lang::En => en,
    }
}
