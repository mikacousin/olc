//! 2D lighting plan canvas renderer (stage, underlay, scenery, rigging, fixtures, annotations, HUD).

mod background;
mod fixtures;
mod overlays;
mod rigging;
mod scenery;

use super::*;

pub(super) type SnapPlanObjectFn<'a> =
    &'a dyn Fn(&PlanCamera, egui::Pos2) -> ([f32; 2], Option<f32>, Option<&'static str>);

pub(super) struct PlanRenderCtx<'a> {
    pub(super) painter: &'a egui::Painter,
    pub(super) rect: egui::Rect,
    pub(super) camera: &'a PlanCamera,
    pub(super) settings: &'a PlanSettings,
    pub(super) patch: &'a Patch,
    pub(super) pal: &'a PlanPalette,
    pub(super) proj: PlanProjection,
    pub(super) proj_str: &'a str,
    pub(super) p_idx: usize,
    pub(super) proj_slot_offset: u32,
    pub(super) resolved: &'a [ResolvedFixture],
    pub(super) scenery: &'a Arc<Vec<SceneryMesh>>,
    pub(super) scene_assets: &'a HashMap<String, viz_core::SceneAsset>,
    pub(super) fixture_models: &'a HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    pub(super) model_quality: FixtureModelQuality,
    pub(super) selected_pipe: Option<&'a str>,
    pub(super) selected_drapery: Option<&'a str>,
    pub(super) selected_focus_point: Option<&'a str>,
    pub(super) selected_annotation: Option<&'a str>,
    pub(super) selected_scene_object: Option<&'a str>,
    pub(super) selected_underlay_uid: Option<&'a str>,
    pub(super) underlay_draws: &'a [PlanUnderlayDrawItem],
    pub(super) dwg_preview: &'a [crate::dwg_detect::DetectedFixture3D],
    pub(super) dwg_pipes_preview: &'a [crate::dwg_detect::DetectedPipe3D],
    pub(super) dwg_draperies_preview: &'a [crate::dwg_detect::DetectedDrapery3D],
    pub(super) dwg_section_overlay: Option<&'a crate::dwg_detect::SectionAlignmentReport>,
    pub(super) selected_fixtures: &'a [String],
    pub(super) alt_held: bool,
    pub(super) shift_held: bool,
    pub(super) canvas_hovered: bool,
    pub(super) canvas_hover_pos: Option<egui::Pos2>,
    pub(super) layer_order: &'a HashMap<String, i32>,
    pub(super) underlay_st: viz_core::EffectiveLayerState,
    pub(super) stage_st: viz_core::EffectiveLayerState,
    pub(super) scenery_st: viz_core::EffectiveLayerState,
    pub(super) rigging_st: viz_core::EffectiveLayerState,
    pub(super) ann_st: viz_core::EffectiveLayerState,
    pub(super) snappable_pipes: &'a [viz_core::LightingPipe],
    pub(super) detected_pipes: &'a [DetectedPipe],
    pub(super) preview_fix: Option<&'a Fixture>,
    pub(super) get_layer_state: &'a dyn Fn(&str) -> viz_core::EffectiveLayerState,
    pub(super) resolve_point: &'a dyn Fn(&PlanCamera, egui::Pos2) -> [f32; 2],
    pub(super) sym_size: f32,
    pub(super) hover_pos: Option<egui::Pos2>,
    pub(super) snap_plan_object: SnapPlanObjectFn<'a>,
}

pub(in crate::plan_view) struct PlanFramePass<'a> {
    pub(in crate::plan_view) outer_rect: egui::Rect,
    pub(in crate::plan_view) rect: egui::Rect,
    pub(in crate::plan_view) selected_fixtures: &'a [String],
    pub(in crate::plan_view) proj: PlanProjection,
    pub(in crate::plan_view) proj_str: &'a str,
    pub(in crate::plan_view) alt_held: bool,
    pub(in crate::plan_view) shift_held: bool,
    pub(in crate::plan_view) canvas_hovered: bool,
    pub(in crate::plan_view) canvas_hover_pos: Option<egui::Pos2>,
    pub(in crate::plan_view) layer_order: &'a HashMap<String, i32>,
    pub(in crate::plan_view) underlay_st: viz_core::EffectiveLayerState,
    pub(in crate::plan_view) stage_st: viz_core::EffectiveLayerState,
    pub(in crate::plan_view) scenery_st: viz_core::EffectiveLayerState,
    pub(in crate::plan_view) rigging_st: viz_core::EffectiveLayerState,
    pub(in crate::plan_view) ann_st: viz_core::EffectiveLayerState,
    pub(in crate::plan_view) snappable_pipes: &'a [viz_core::LightingPipe],
    pub(in crate::plan_view) detected_pipes: &'a [DetectedPipe],
    pub(in crate::plan_view) preview_fix: Option<&'a Fixture>,
    pub(in crate::plan_view) get_layer_state: &'a dyn Fn(&str) -> viz_core::EffectiveLayerState,
    pub(in crate::plan_view) resolve_point: &'a dyn Fn(&PlanCamera, egui::Pos2) -> [f32; 2],
    pub(in crate::plan_view) snap_plan_object: SnapPlanObjectFn<'a>,
}

pub(in crate::plan_view) fn draw_plan_canvas(
    ui: &mut egui::Ui,
    response: egui::Response,
    camera: &PlanCamera,
    settings: &PlanSettings,
    state: &mut PlanInteractionState,
    input: &PlanViewInput<'_>,
    frame: &PlanFramePass<'_>,
) {
    let PlanViewInput {
        patch,
        resolved,
        scenery,
        scene_assets,
        fixture_models,
        model_quality,
        insert_entry: _,
        selected_pipe,
        selected_drapery,
        selected_focus_point,
        selected_annotation,
        selected_scene_object,
        selected_underlay_uid,
        underlay_rt: _,
        underlay_draws,
        dwg_preview,
        dwg_pipes_preview,
        dwg_draperies_preview,
        dwg_section_overlay,
    } = *input;
    let PlanFramePass {
        outer_rect,
        rect,
        selected_fixtures,
        proj,
        proj_str,
        alt_held,
        shift_held,
        canvas_hovered,
        canvas_hover_pos,
        layer_order,
        underlay_st,
        stage_st,
        scenery_st,
        rigging_st,
        ann_st,
        snappable_pipes,
        detected_pipes,
        preview_fix,
        get_layer_state,
        resolve_point,
        snap_plan_object,
    } = *frame;
    let pal = PlanPalette::for_theme(settings.paper_theme);
    let p_idx = proj_cache_idx(proj) as usize;
    let proj_slot_offset = (p_idx as u32) * 1000;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg);

    let sym_size = (camera.pixels_per_meter * 0.24).clamp(7.0, 22.0);
    let hover_pos = response.hover_pos();

    let ctx = PlanRenderCtx {
        painter: &painter,
        rect,
        camera,
        settings,
        patch,
        pal: &pal,
        proj,
        proj_str,
        p_idx,
        proj_slot_offset,
        resolved,
        scenery,
        scene_assets,
        fixture_models,
        model_quality,
        selected_pipe,
        selected_drapery,
        selected_focus_point,
        selected_annotation,
        selected_scene_object,
        selected_underlay_uid,
        underlay_draws,
        dwg_preview,
        dwg_pipes_preview,
        dwg_draperies_preview,
        dwg_section_overlay,
        selected_fixtures,
        alt_held,
        shift_held,
        canvas_hovered,
        canvas_hover_pos,
        layer_order,
        underlay_st,
        stage_st,
        scenery_st,
        rigging_st,
        ann_st,
        snappable_pipes,
        detected_pipes,
        preview_fix,
        get_layer_state,
        resolve_point,
        sym_size,
        hover_pos,
        snap_plan_object,
    };

    background::draw_stage_and_underlays(&ctx, state);
    scenery::draw_scenery_and_decks(&ctx, ui, state);
    background::draw_page_boundary(&ctx);
    rigging::draw_rigging(&ctx, state);
    let hovered_fixture = fixtures::draw_fixtures_and_annotations(&ctx, ui, response, state);
    overlays::draw_overlays(&ctx, ui, state, hovered_fixture);

    // 8. CAD Rulers (top + left with live cursor tracking)
    draw_plan_rulers(
        &ui.painter_at(outer_rect),
        &super::chrome::RulerView {
            outer_rect,
            canvas_rect: rect,
            camera,
            proj,
            user_origin: patch.stage.user_origin,
            hover_world: state.hover_world,
        },
        &pal,
    );
}
