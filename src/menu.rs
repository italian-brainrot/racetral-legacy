use bevy::{
    camera::RenderTarget,
    picking::hover::Hovered,
    prelude::*,
    ui::IsDefaultUiCamera,
    ui::Pressed,
    ui_widgets::{Activate, Button},
};

use crate::content::{ContentCatalog, MapDefinition, VehicleDefinition};

const INK: Color = Color::srgb(0.96, 0.93, 0.84);
const MUTED: Color = Color::srgb(0.65, 0.69, 0.67);
const ACCENT: Color = Color::srgb(1.0, 0.69, 0.24);
const PANEL: Color = Color::srgb(0.075, 0.095, 0.10);
const PANEL_LIGHT: Color = Color::srgb(0.12, 0.145, 0.15);
const BACKGROUND: Color = Color::srgb(0.025, 0.035, 0.04);
const BUTTON: Color = Color::srgb(0.14, 0.17, 0.18);
const BUTTON_HOVER: Color = Color::srgb(0.22, 0.26, 0.26);
const BUTTON_PRESSED: Color = Color::srgb(0.32, 0.36, 0.34);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuScreen {
    #[default]
    Main,
    FreeRoam,
    Playing,
}

impl MenuScreen {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::FreeRoam => "free_roam",
            Self::Playing => "playing",
        }
    }
}

#[derive(Resource, Clone, Debug, Default)]
pub struct MenuState {
    pub screen: MenuScreen,
    /// Set by the Start button. The main app consumes this after the menu
    /// systems have finished, then builds the selected world.
    pub start_requested: bool,
}

#[derive(Resource, Clone, Debug)]
pub struct FreeRoamSelection {
    pub vehicle_id: String,
    pub track_id: String,
}

impl FreeRoamSelection {
    pub fn new(catalog: &ContentCatalog) -> Self {
        Self {
            vehicle_id: catalog
                .vehicles
                .first()
                .map(|vehicle| vehicle.id.clone())
                .unwrap_or_default(),
            track_id: catalog
                .maps
                .first()
                .map(|map| map.id.clone())
                .unwrap_or_default(),
        }
    }

    pub fn vehicle<'a>(&self, catalog: &'a ContentCatalog) -> Option<&'a VehicleDefinition> {
        catalog.vehicle(&self.vehicle_id)
    }

    pub fn track<'a>(&self, catalog: &'a ContentCatalog) -> Option<&'a MapDefinition> {
        catalog.map(&self.track_id)
    }

    pub fn cycle_vehicle(&mut self, catalog: &ContentCatalog, direction: isize) {
        self.vehicle_id = cycle_id(
            &catalog
                .vehicles
                .iter()
                .map(|vehicle| vehicle.id.clone())
                .collect::<Vec<_>>(),
            &self.vehicle_id,
            direction,
        );
    }

    pub fn cycle_track(&mut self, catalog: &ContentCatalog, direction: isize) {
        self.track_id = cycle_id(
            &catalog
                .maps
                .iter()
                .map(|map| map.id.clone())
                .collect::<Vec<_>>(),
            &self.track_id,
            direction,
        );
    }
}

fn cycle_id(ids: &[String], current: &str, direction: isize) -> String {
    if ids.is_empty() {
        return current.to_owned();
    }
    let current_index = ids.iter().position(|id| id == current).unwrap_or(0) as isize;
    let next = (current_index + direction).rem_euclid(ids.len() as isize) as usize;
    ids[next].clone()
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    FreeRoam,
    Back,
    Start,
    PreviousVehicle,
    NextVehicle,
    PreviousTrack,
    NextTrack,
}

/// A menu request can come from a button or from the local control socket.
/// Keeping both on the same path makes automated menu tests exercise the same
/// selection logic as pointer input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuRequest {
    Action(MenuAction),
    SelectVehicle(String),
    SelectTrack(String),
}

#[derive(Component)]
pub struct MenuRoot;

#[derive(Component)]
pub struct MenuCamera;

/// Spawn the 2D camera used by the menu. The same render target is later used
/// by the 3D gameplay camera, including in windowless screenshot mode.
pub fn spawn_menu(
    commands: &mut Commands,
    target: RenderTarget,
    state: &MenuState,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
) {
    commands.spawn((
        Camera2d,
        target,
        IsDefaultUiCamera,
        MenuCamera,
        Name::new("Menu camera"),
    ));
    spawn_menu_screen(commands, state.screen, selection, catalog);
}

fn spawn_menu_screen(
    commands: &mut Commands,
    screen: MenuScreen,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
) {
    match screen {
        MenuScreen::Main => spawn_main_menu(commands),
        MenuScreen::FreeRoam => spawn_free_roam(commands, selection, catalog),
        MenuScreen::Playing => {}
    }
}

fn menu_root(commands: &mut Commands, name: &'static str) -> Entity {
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            BackgroundColor(BACKGROUND),
            MenuRoot,
            Name::new(name),
        ))
        .id()
}

fn spawn_main_menu(commands: &mut Commands) {
    let root = menu_root(commands, "Main menu");
    commands.entity(root).with_children(|parent| {
        // A restrained desert-inspired palette keeps the menu readable while
        // leaving room for the game's own art to become the focus in play.
        parent
            .spawn((Node {
                position_type: PositionType::Absolute,
                left: px(48.0),
                top: px(34.0),
                flex_direction: FlexDirection::Row,
                column_gap: px(12.0),
                ..default()
            },))
            .with_children(|header| {
                header.spawn(menu_text("RACETRAL", 15.0, ACCENT));
                header.spawn(menu_text("OFF-ROAD SANDBOX  /  01", 11.0, MUTED));
            });

        parent
            .spawn((Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                padding: UiRect::all(px(24.0)),
                ..default()
            },))
            .with_children(|center| {
                center
                    .spawn((
                        Node {
                            width: px(500.0),
                            padding: UiRect::all(px(38.0)),
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            row_gap: px(18.0),
                            border_radius: BorderRadius::all(px(10.0)),
                            border: UiRect::all(px(1.0)),
                            ..default()
                        },
                        BackgroundColor(PANEL),
                        BorderColor::all(Color::srgb(0.20, 0.24, 0.24)),
                    ))
                    .with_children(|panel| {
                        panel.spawn(menu_text("FIND YOUR LINE", 12.0, ACCENT));
                        panel.spawn(menu_text("RACETRAL", 64.0, INK));
                        panel.spawn(menu_text(
                            "A modern reimagining of the open-road sandbox.",
                            15.0,
                            MUTED,
                        ));
                        panel.spawn(menu_button(MenuAction::FreeRoam, "FREE ROAM", true));
                        panel.spawn(menu_text(
                            "Choose a vehicle and a track. Then let the dunes decide.",
                            11.0,
                            MUTED,
                        ));
                    });
            });

        parent.spawn((
            menu_text("ONE RIDE. ONE TRACK. ENDLESS ROAD.", 10.0, MUTED),
            Node {
                position_type: PositionType::Absolute,
                left: px(48.0),
                bottom: px(30.0),
                ..default()
            },
        ));
    });
}

fn spawn_free_roam(
    commands: &mut Commands,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
) {
    let vehicle = selection.vehicle(catalog);
    let track = selection.track(catalog);
    let vehicle_name = vehicle
        .map(|vehicle| vehicle.name.clone())
        .unwrap_or_else(|| selection.vehicle_id.clone());
    let vehicle_description = vehicle
        .map(|vehicle| vehicle.description.clone())
        .unwrap_or_else(|| "Select an available vehicle.".into());
    let track_name = track
        .map(|map| map.name.clone())
        .unwrap_or_else(|| selection.track_id.clone());
    let track_description = track
        .map(|map| {
            format!(
                "{} m across  /  {} static landmarks",
                map.size as u32,
                map.rocks.len()
            )
        })
        .unwrap_or_else(|| "Select an available track.".into());

    let root = menu_root(commands, "Free roam setup");
    commands.entity(root).with_children(|parent| {
        parent
            .spawn((Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                padding: UiRect::axes(px(54.0), px(32.0)),
                flex_direction: FlexDirection::Column,
                row_gap: px(20.0),
                ..default()
            },))
            .with_children(|page| {
                page.spawn((Node {
                    width: Val::Percent(100.0),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },))
                    .with_children(|header| {
                        header.spawn(menu_button(MenuAction::Back, "BACK", false));
                        header.spawn(menu_text("FREE ROAM  /  SETUP", 12.0, MUTED));
                    });

                page.spawn(menu_text("WHERE TO TODAY?", 38.0, INK));
                page.spawn(menu_text(
                    "Pick your ride and your playground.",
                    14.0,
                    MUTED,
                ));

                page.spawn((Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::Center,
                    column_gap: px(20.0),
                    ..default()
                },))
                    .with_children(|cards| {
                        cards.spawn(selection_card(
                            "VEHICLE",
                            &vehicle_name,
                            &vehicle_description,
                            MenuAction::PreviousVehicle,
                            MenuAction::NextVehicle,
                        ));
                        cards.spawn(selection_card(
                            "TRACK",
                            &track_name,
                            &track_description,
                            MenuAction::PreviousTrack,
                            MenuAction::NextTrack,
                        ));
                    });

                page.spawn((Node {
                    width: Val::Percent(100.0),
                    justify_content: JustifyContent::Center,
                    ..default()
                },))
                    .with_children(|start| {
                        start.spawn(menu_button(MenuAction::Start, "START FREE ROAM", true));
                    });
                page.spawn(menu_text(
                    "W/S THROTTLE   A/D STEER   SPACE HANDBRAKE   C CAMERA",
                    10.0,
                    MUTED,
                ));
            });
    });
}

/// Build a selectable content card. The returned entity already has its
/// children, so callers only need to spawn it into a row.
fn selection_card(
    label: &str,
    name: &str,
    description: &str,
    previous: MenuAction,
    next: MenuAction,
) -> impl Bundle {
    (
        Node {
            width: px(500.0),
            height: px(184.0),
            padding: UiRect::all(px(22.0)),
            flex_direction: FlexDirection::Column,
            row_gap: px(12.0),
            border_radius: BorderRadius::all(px(8.0)),
            border: UiRect::all(px(1.0)),
            ..default()
        },
        BackgroundColor(PANEL_LIGHT),
        BorderColor::all(Color::srgb(0.22, 0.27, 0.27)),
        children![
            (
                Node {
                    width: Val::Percent(100.0),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    menu_text(label, 11.0, ACCENT),
                    (
                        Node {
                            flex_direction: FlexDirection::Row,
                            column_gap: px(8.0),
                            ..default()
                        },
                        children![
                            menu_button(previous, "PREV", false),
                            menu_button(next, "NEXT", false)
                        ]
                    )
                ]
            ),
            menu_text(name, 27.0, INK),
            menu_text(description, 12.0, MUTED)
        ],
    )
}

fn menu_button(action: MenuAction, label: &str, primary: bool) -> impl Bundle {
    let (width, height) = if primary {
        (px(360.0), px(60.0))
    } else {
        (px(76.0), px(40.0))
    };
    (
        Button,
        Hovered::default(),
        action,
        Node {
            width,
            height,
            padding: UiRect::all(px(10.0)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border_radius: BorderRadius::all(px(5.0)),
            border: UiRect::all(px(1.0)),
            ..default()
        },
        BackgroundColor(if primary { ACCENT } else { BUTTON }),
        BorderColor::all(if primary {
            ACCENT
        } else {
            Color::srgb(0.32, 0.38, 0.38)
        }),
        children![menu_text(
            label,
            if primary { 15.0 } else { 10.0 },
            if primary { BACKGROUND } else { INK }
        )],
    )
}

fn menu_text(
    value: impl Into<String>,
    size: f32,
    color: Color,
) -> (Text, TextFont, TextColor, TextShadow) {
    (
        Text::new(value),
        TextFont {
            font_size: bevy::text::FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        // Bevy 0.20 gives Text a default 4 px shadow through required
        // components. Menu labels are small enough that this reads as a
        // duplicate glyph, so explicitly disable the displacement.
        TextShadow {
            offset: Vec2::ZERO,
            ..default()
        },
    )
}

/// React to Bevy's pointer/keyboard button activation event. The action is
/// stored on the button so one observer can serve every menu screen.
pub fn handle_menu_activation(
    event: On<Activate>,
    actions: Query<&MenuAction>,
    mut commands: Commands,
    mut state: ResMut<MenuState>,
    mut selection: ResMut<FreeRoamSelection>,
    catalog: Res<ContentCatalog>,
) {
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    apply_menu_request(
        MenuRequest::Action(*action),
        &mut commands,
        &mut state,
        &mut selection,
        &catalog,
    );
}

pub fn apply_menu_request(
    request: MenuRequest,
    commands: &mut Commands,
    state: &mut MenuState,
    selection: &mut FreeRoamSelection,
    catalog: &ContentCatalog,
) {
    if state.screen == MenuScreen::Playing {
        return;
    }
    // Navigation or another selection supersedes a pending Start request.
    // This matters when socket commands arrive between two rendered frames.
    if !matches!(&request, MenuRequest::Action(MenuAction::Start)) {
        state.start_requested = false;
    }

    match request {
        MenuRequest::Action(MenuAction::FreeRoam) => {
            state.screen = MenuScreen::FreeRoam;
            rebuild_menu(commands, state, selection, catalog);
        }
        MenuRequest::Action(MenuAction::Back) => {
            state.screen = MenuScreen::Main;
            rebuild_menu(commands, state, selection, catalog);
        }
        MenuRequest::Action(MenuAction::Start) => {
            if state.screen == MenuScreen::FreeRoam {
                state.start_requested = true;
            }
        }
        MenuRequest::Action(MenuAction::PreviousVehicle) => {
            selection.cycle_vehicle(catalog, -1);
            rebuild_menu(commands, state, selection, catalog);
        }
        MenuRequest::Action(MenuAction::NextVehicle) => {
            selection.cycle_vehicle(catalog, 1);
            rebuild_menu(commands, state, selection, catalog);
        }
        MenuRequest::Action(MenuAction::PreviousTrack) => {
            selection.cycle_track(catalog, -1);
            rebuild_menu(commands, state, selection, catalog);
        }
        MenuRequest::Action(MenuAction::NextTrack) => {
            selection.cycle_track(catalog, 1);
            rebuild_menu(commands, state, selection, catalog);
        }
        MenuRequest::SelectVehicle(id) => {
            if catalog.vehicle(&id).is_some() {
                selection.vehicle_id = id;
                rebuild_menu(commands, state, selection, catalog);
            } else {
                warn!("Ignoring unknown vehicle selection: {id}");
            }
        }
        MenuRequest::SelectTrack(id) => {
            if catalog.map(&id).is_some() {
                selection.track_id = id;
                rebuild_menu(commands, state, selection, catalog);
            } else {
                warn!("Ignoring unknown track selection: {id}");
            }
        }
    }
}

fn rebuild_menu(
    commands: &mut Commands,
    state: &MenuState,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
) {
    commands.despawn_all::<With<MenuRoot>>();
    spawn_menu_screen(commands, state.screen, selection, catalog);
}

pub fn update_button_style(
    mut buttons: Query<
        (
            &MenuAction,
            &Hovered,
            Has<Pressed>,
            &mut BackgroundColor,
            &mut BorderColor,
        ),
        With<Button>,
    >,
) {
    for (action, hovered, pressed, mut background, mut border) in &mut buttons {
        let primary = matches!(action, MenuAction::FreeRoam | MenuAction::Start);
        let color = if pressed {
            if primary { ACCENT } else { BUTTON_PRESSED }
        } else if hovered.get() {
            if primary {
                Color::srgb(1.0, 0.80, 0.43)
            } else {
                BUTTON_HOVER
            }
        } else if primary {
            ACCENT
        } else {
            BUTTON
        };
        background.0 = color;
        border.set_all(if primary {
            if hovered.get() { INK } else { ACCENT }
        } else if hovered.get() {
            ACCENT
        } else {
            Color::srgb(0.32, 0.38, 0.38)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_defaults_to_the_first_catalog_entries() {
        let catalog = ContentCatalog::load().unwrap();
        let selection = FreeRoamSelection::new(&catalog);
        assert_eq!(selection.vehicle_id, catalog.vehicles[0].id);
        assert_eq!(selection.track_id, catalog.maps[0].id);
    }

    #[test]
    fn cycling_wraps_in_both_directions() {
        assert_eq!(cycle_id(&["a".into(), "b".into()], "a", -1), "b");
        assert_eq!(cycle_id(&["a".into(), "b".into()], "b", 1), "a");
        assert_eq!(cycle_id(&[], "a", 1), "a");
    }

    #[test]
    fn button_activation_opens_free_roam() {
        let catalog = ContentCatalog::load().unwrap();
        let selection = FreeRoamSelection::new(&catalog);
        let mut app = App::new();
        app.insert_resource(catalog)
            .insert_resource(selection)
            .insert_resource(MenuState::default())
            .add_observer(handle_menu_activation);
        let button = app.world_mut().spawn((Button, MenuAction::FreeRoam)).id();
        app.world_mut()
            .commands()
            .trigger(Activate { entity: button });
        app.finish();
        app.cleanup();
        app.update();
        assert_eq!(
            app.world().resource::<MenuState>().screen,
            MenuScreen::FreeRoam
        );
    }

    #[test]
    fn menu_screen_names_are_stable_for_control_status() {
        assert_eq!(MenuScreen::Main.as_str(), "main");
        assert_eq!(MenuScreen::FreeRoam.as_str(), "free_roam");
        assert_eq!(MenuScreen::Playing.as_str(), "playing");
    }
}
