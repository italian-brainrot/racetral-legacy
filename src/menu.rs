use bevy::{
    camera::RenderTarget,
    picking::hover::Hovered,
    prelude::*,
    ui::{IsDefaultUiCamera, Pressed, widget::NodeImageMode},
    ui_widgets::{Activate, Button, ScrollArea},
};

use crate::{
    content::{ContentCatalog, MapDefinition, VehicleDefinition},
    previews::MenuPreviews,
};

const INK: Color = Color::srgb(0.96, 0.93, 0.84);
const MUTED: Color = Color::srgb(0.65, 0.69, 0.67);
const ACCENT: Color = Color::srgb(1.0, 0.69, 0.24);
const PANEL: Color = Color::srgb(0.075, 0.095, 0.10);
const PANEL_LIGHT: Color = Color::srgb(0.12, 0.145, 0.15);
const BACKGROUND: Color = Color::srgb(0.025, 0.035, 0.04);
const BUTTON: Color = Color::srgb(0.14, 0.17, 0.18);
const BUTTON_HOVER: Color = Color::srgb(0.22, 0.26, 0.26);
const BUTTON_PRESSED: Color = Color::srgb(0.32, 0.36, 0.34);
const SELECTED: Color = Color::srgb(0.20, 0.23, 0.19);
const SELECTED_HOVER: Color = Color::srgb(0.28, 0.30, 0.23);
const CARD_BORDER: Color = Color::srgb(0.22, 0.27, 0.27);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuScreen {
    #[default]
    Main,
    /// The first free-roam step: the vehicle grid.
    FreeRoam,
    /// The second free-roam step: the map grid.
    FreeRoamMap,
    /// A final confirmation before the selected world is built.
    FreeRoamReview,
    Playing,
}

impl MenuScreen {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::FreeRoam => "free_roam",
            Self::FreeRoamMap => "free_roam_map",
            Self::FreeRoamReview => "free_roam_review",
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
    ChooseVehicle,
    ChooseTrack,
}

/// Identifies the catalog entry behind a grid card. The card and its action
/// are separate so the same observer can serve ordinary menu buttons and
/// data-driven content buttons.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Vehicle(String),
    Map(String),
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
    previews: &MenuPreviews,
) {
    commands.spawn((
        Camera2d,
        target,
        IsDefaultUiCamera,
        MenuCamera,
        Name::new("Menu camera"),
    ));
    spawn_menu_screen(commands, state.screen, selection, catalog, previews);
}

fn spawn_menu_screen(
    commands: &mut Commands,
    screen: MenuScreen,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
    previews: &MenuPreviews,
) {
    match screen {
        MenuScreen::Main => spawn_main_menu(commands),
        MenuScreen::FreeRoam => spawn_free_roam_vehicles(commands, catalog, previews),
        MenuScreen::FreeRoamMap => spawn_free_roam_maps(commands, selection, catalog, previews),
        MenuScreen::FreeRoamReview => {
            spawn_free_roam_review(commands, selection, catalog, previews)
        }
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
            .spawn(Node {
                position_type: PositionType::Absolute,
                left: px(48.0),
                top: px(34.0),
                flex_direction: FlexDirection::Row,
                column_gap: px(12.0),
                ..default()
            })
            .with_children(|header| {
                header.spawn(menu_text("RACETRAL", 15.0, ACCENT));
                header.spawn(menu_text("OFF-ROAD SANDBOX  /  01", 11.0, MUTED));
            });

        parent
            .spawn(Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                padding: UiRect::all(px(24.0)),
                ..default()
            })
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
                            "Choose a vehicle, then a track. Then let the dunes decide.",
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

fn flow_header(step: &str, count: Option<usize>) -> impl Bundle {
    (
        Node {
            width: Val::Percent(100.0),
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            ..default()
        },
        children![
            menu_button(MenuAction::Back, "BACK", false),
            menu_text(format!("FREE ROAM  /  {step}"), 12.0, MUTED),
            menu_text(
                count
                    .map(|count| format!("{count} AVAILABLE"))
                    .unwrap_or_else(|| "READY".into()),
                10.0,
                MUTED
            )
        ],
    )
}

fn spawn_free_roam_vehicles(
    commands: &mut Commands,
    catalog: &ContentCatalog,
    previews: &MenuPreviews,
) {
    let root = menu_root(commands, "Free roam — choose vehicle");
    commands.entity(root).with_children(|page| {
        page.spawn(Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            padding: UiRect::axes(px(54.0), px(28.0)),
            flex_direction: FlexDirection::Column,
            row_gap: px(14.0),
            ..default()
        })
        .with_children(|page| {
            page.spawn(flow_header("01 / VEHICLE", Some(catalog.vehicles.len())));
            page.spawn(menu_text("CHOOSE YOUR RIDE", 38.0, INK));
            page.spawn(menu_text(
                "Select a vehicle to continue to the track grid.",
                14.0,
                MUTED,
            ));
            page.spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::FlexStart,
                    column_gap: px(18.0),
                    row_gap: px(18.0),
                    max_height: px(330.0),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                ScrollArea,
            ))
            .with_children(|grid| {
                for vehicle in &catalog.vehicles {
                    grid.spawn(vehicle_card(
                        vehicle,
                        previews.vehicle(&vehicle.id).unwrap_or_default(),
                    ));
                }
            });
            page.spawn(menu_text("SELECT A VEHICLE TO CONTINUE", 10.0, ACCENT));
        });
    });
}

fn spawn_free_roam_maps(
    commands: &mut Commands,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
    previews: &MenuPreviews,
) {
    let selected_vehicle = selection
        .vehicle(catalog)
        .map(|vehicle| vehicle.name.as_str())
        .unwrap_or(selection.vehicle_id.as_str());
    let root = menu_root(commands, "Free roam — choose track");
    commands.entity(root).with_children(|page| {
        page.spawn(Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            padding: UiRect::axes(px(54.0), px(28.0)),
            flex_direction: FlexDirection::Column,
            row_gap: px(14.0),
            ..default()
        })
        .with_children(|page| {
            page.spawn(flow_header("02 / TRACK", Some(catalog.maps.len())));
            page.spawn(menu_text("CHOOSE YOUR PLAYGROUND", 38.0, INK));
            page.spawn(menu_text(
                format!("{selected_vehicle}  /  select a track to review your ride."),
                14.0,
                MUTED,
            ));
            page.spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::FlexStart,
                    column_gap: px(18.0),
                    row_gap: px(18.0),
                    max_height: px(330.0),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                ScrollArea,
            ))
            .with_children(|grid| {
                for map in &catalog.maps {
                    grid.spawn(map_card(map, previews.map(&map.id).unwrap_or_default()));
                }
            });
            page.spawn(menu_text("SELECT A TRACK TO CONTINUE", 10.0, ACCENT));
        });
    });
}

fn spawn_free_roam_review(
    commands: &mut Commands,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
    previews: &MenuPreviews,
) {
    let vehicle = selection.vehicle(catalog);
    let track = selection.track(catalog);
    let vehicle_name = vehicle
        .map(|vehicle| vehicle.name.clone())
        .unwrap_or_else(|| selection.vehicle_id.clone());
    let vehicle_description = vehicle
        .map(|vehicle| vehicle.description.clone())
        .unwrap_or_else(|| "Selected vehicle".into());
    let track_name = track
        .map(|map| map.name.clone())
        .unwrap_or_else(|| selection.track_id.clone());
    let track_description = track
        .map(map_description)
        .unwrap_or_else(|| "Selected track".into());
    let root = menu_root(commands, "Free roam — review");
    commands.entity(root).with_children(|page| {
        page.spawn(Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            padding: UiRect::axes(px(54.0), px(28.0)),
            flex_direction: FlexDirection::Column,
            row_gap: px(16.0),
            ..default()
        })
        .with_children(|page| {
            page.spawn(flow_header("03 / READY", None));
            page.spawn(menu_text("READY TO ROAM?", 38.0, INK));
            page.spawn(menu_text(
                "Your ride and playground are selected.",
                14.0,
                MUTED,
            ));
            page.spawn(Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::FlexStart,
                column_gap: px(20.0),
                ..default()
            })
            .with_children(|cards| {
                cards.spawn(review_card(
                    "VEHICLE",
                    vehicle_name,
                    vehicle_description,
                    previews.vehicle(&selection.vehicle_id).unwrap_or_default(),
                ));
                cards.spawn(review_card(
                    "TRACK",
                    track_name,
                    track_description,
                    previews.map(&selection.track_id).unwrap_or_default(),
                ));
            });
            page.spawn(Node {
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            })
            .with_children(|start| {
                start.spawn(menu_button(MenuAction::Start, "START FREE ROAM", true));
            });
            page.spawn(menu_text("BACK RETURNS TO THE TRACK GRID", 10.0, MUTED));
        });
    });
}

fn map_description(map: &MapDefinition) -> String {
    format!(
        "{} m across  /  {} landmarks  /  {} ramps",
        map.size as u32,
        map.rocks.len(),
        map.ramps.len()
    )
}

fn vehicle_card(vehicle: &VehicleDefinition, preview: Handle<Image>) -> impl Bundle {
    (
        Button,
        Hovered::default(),
        MenuAction::ChooseVehicle,
        MenuItem::Vehicle(vehicle.id.clone()),
        Node {
            width: px(280.0),
            height: px(306.0),
            padding: UiRect::all(px(10.0)),
            flex_direction: FlexDirection::Column,
            row_gap: px(8.0),
            border_radius: BorderRadius::all(px(8.0)),
            border: UiRect::all(px(1.0)),
            ..default()
        },
        BackgroundColor(PANEL_LIGHT),
        BorderColor::all(CARD_BORDER),
        children![
            (
                ImageNode::new(preview).with_mode(NodeImageMode::Stretch),
                Node {
                    width: Val::Percent(100.0),
                    height: px(170.0),
                    border_radius: BorderRadius::all(px(5.0)),
                    ..default()
                }
            ),
            card_text(vehicle.name.clone(), 23.0, INK),
            card_text(vehicle.description.clone(), 12.0, MUTED),
            card_text("SELECT VEHICLE  >", 10.0, ACCENT)
        ],
    )
}

fn map_card(map: &MapDefinition, preview: Handle<Image>) -> impl Bundle {
    (
        Button,
        Hovered::default(),
        MenuAction::ChooseTrack,
        MenuItem::Map(map.id.clone()),
        Node {
            width: px(280.0),
            height: px(306.0),
            padding: UiRect::all(px(10.0)),
            flex_direction: FlexDirection::Column,
            row_gap: px(8.0),
            border_radius: BorderRadius::all(px(8.0)),
            border: UiRect::all(px(1.0)),
            ..default()
        },
        BackgroundColor(PANEL_LIGHT),
        BorderColor::all(CARD_BORDER),
        children![
            (
                ImageNode::new(preview).with_mode(NodeImageMode::Stretch),
                Node {
                    width: Val::Percent(100.0),
                    height: px(170.0),
                    border_radius: BorderRadius::all(px(5.0)),
                    ..default()
                }
            ),
            card_text(map.name.clone(), 23.0, INK),
            card_text(map_description(map), 12.0, MUTED),
            card_text("SELECT TRACK  >", 10.0, ACCENT)
        ],
    )
}

fn review_card(
    label: &str,
    name: String,
    description: String,
    preview: Handle<Image>,
) -> impl Bundle {
    (
        Node {
            width: px(430.0),
            height: px(264.0),
            padding: UiRect::all(px(12.0)),
            flex_direction: FlexDirection::Column,
            row_gap: px(7.0),
            border_radius: BorderRadius::all(px(8.0)),
            border: UiRect::all(px(1.0)),
            ..default()
        },
        BackgroundColor(PANEL_LIGHT),
        BorderColor::all(CARD_BORDER),
        children![
            menu_text(label, 10.0, ACCENT),
            (
                ImageNode::new(preview).with_mode(NodeImageMode::Stretch),
                Node {
                    width: Val::Percent(100.0),
                    height: px(137.0),
                    border_radius: BorderRadius::all(px(5.0)),
                    ..default()
                }
            ),
            card_text(name, 23.0, INK),
            card_text(description, 12.0, MUTED)
        ],
    )
}

fn card_text(
    value: impl Into<String>,
    size: f32,
    color: Color,
) -> (Text, TextFont, TextColor, TextShadow, Node) {
    let (text, font, text_color, shadow) = menu_text(value, size, color);
    (
        text,
        font,
        text_color,
        shadow,
        Node {
            width: Val::Percent(100.0),
            ..default()
        },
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

/// React to Bevy's pointer/keyboard button activation event. Grid cards carry
/// a `MenuItem`; ordinary buttons carry only a `MenuAction`.
pub fn handle_menu_activation(
    event: On<Activate>,
    actions: Query<(&MenuAction, Option<&MenuItem>)>,
    mut commands: Commands,
    mut state: ResMut<MenuState>,
    mut selection: ResMut<FreeRoamSelection>,
    catalog: Res<ContentCatalog>,
    previews: Res<MenuPreviews>,
) {
    let Ok((action, item)) = actions.get(event.entity) else {
        return;
    };
    let request = match action {
        MenuAction::ChooseVehicle => match item {
            Some(MenuItem::Vehicle(id)) => MenuRequest::SelectVehicle(id.clone()),
            _ => return,
        },
        MenuAction::ChooseTrack => match item {
            Some(MenuItem::Map(id)) => MenuRequest::SelectTrack(id.clone()),
            _ => return,
        },
        _ => MenuRequest::Action(*action),
    };
    apply_menu_request(
        request,
        &mut commands,
        &mut state,
        &mut selection,
        &catalog,
        &previews,
    );
}

pub fn apply_menu_request(
    request: MenuRequest,
    commands: &mut Commands,
    state: &mut MenuState,
    selection: &mut FreeRoamSelection,
    catalog: &ContentCatalog,
    previews: &MenuPreviews,
) {
    if state.screen == MenuScreen::Playing {
        return;
    }
    let in_free_roam = matches!(
        state.screen,
        MenuScreen::FreeRoam | MenuScreen::FreeRoamMap | MenuScreen::FreeRoamReview
    );
    // Navigation or another selection supersedes a pending Start request.
    // This matters when socket commands arrive between two rendered frames.
    if !matches!(&request, MenuRequest::Action(MenuAction::Start)) {
        state.start_requested = false;
    }

    match request {
        MenuRequest::Action(MenuAction::FreeRoam) => {
            state.screen = MenuScreen::FreeRoam;
            rebuild_menu(commands, state, selection, catalog, previews);
        }
        MenuRequest::Action(MenuAction::Back) => {
            state.screen = match state.screen {
                MenuScreen::FreeRoamMap => MenuScreen::FreeRoam,
                MenuScreen::FreeRoamReview => MenuScreen::FreeRoamMap,
                _ => MenuScreen::Main,
            };
            rebuild_menu(commands, state, selection, catalog, previews);
        }
        MenuRequest::Action(MenuAction::Start) => {
            if in_free_roam {
                state.start_requested = true;
            }
        }
        MenuRequest::Action(MenuAction::PreviousVehicle) => {
            selection.cycle_vehicle(catalog, -1);
            rebuild_menu(commands, state, selection, catalog, previews);
        }
        MenuRequest::Action(MenuAction::NextVehicle) => {
            selection.cycle_vehicle(catalog, 1);
            rebuild_menu(commands, state, selection, catalog, previews);
        }
        MenuRequest::Action(MenuAction::PreviousTrack) => {
            selection.cycle_track(catalog, -1);
            rebuild_menu(commands, state, selection, catalog, previews);
        }
        MenuRequest::Action(MenuAction::NextTrack) => {
            selection.cycle_track(catalog, 1);
            rebuild_menu(commands, state, selection, catalog, previews);
        }
        MenuRequest::SelectVehicle(id) => {
            if catalog.vehicle(&id).is_some() {
                selection.vehicle_id = id;
                if in_free_roam {
                    state.screen = MenuScreen::FreeRoamMap;
                }
                rebuild_menu(commands, state, selection, catalog, previews);
            } else {
                warn!("Ignoring unknown vehicle selection: {id}");
            }
        }
        MenuRequest::SelectTrack(id) => {
            if catalog.map(&id).is_some() {
                selection.track_id = id;
                if in_free_roam {
                    state.screen = MenuScreen::FreeRoamReview;
                }
                rebuild_menu(commands, state, selection, catalog, previews);
            } else {
                warn!("Ignoring unknown track selection: {id}");
            }
        }
        // These actions are translated to requests with an ID by the card
        // observer. They are never meaningful without that ID.
        MenuRequest::Action(MenuAction::ChooseVehicle | MenuAction::ChooseTrack) => {}
    }
}

fn rebuild_menu(
    commands: &mut Commands,
    state: &MenuState,
    selection: &FreeRoamSelection,
    catalog: &ContentCatalog,
    previews: &MenuPreviews,
) {
    commands.despawn_all::<With<MenuRoot>>();
    spawn_menu_screen(commands, state.screen, selection, catalog, previews);
}

pub fn update_button_style(
    mut buttons: Query<
        (
            &MenuAction,
            Option<&MenuItem>,
            &Hovered,
            Has<Pressed>,
            &mut BackgroundColor,
            &mut BorderColor,
        ),
        With<Button>,
    >,
    selection: Res<FreeRoamSelection>,
) {
    for (action, item, hovered, pressed, mut background, mut border) in &mut buttons {
        let primary = matches!(action, MenuAction::FreeRoam | MenuAction::Start);
        let selected = match item {
            Some(MenuItem::Vehicle(id)) => selection.vehicle_id.as_str() == id.as_str(),
            Some(MenuItem::Map(id)) => selection.track_id.as_str() == id.as_str(),
            None => false,
        };
        let color = if pressed {
            if primary {
                ACCENT
            } else if selected {
                SELECTED_HOVER
            } else {
                BUTTON_PRESSED
            }
        } else if hovered.get() {
            if primary {
                Color::srgb(1.0, 0.80, 0.43)
            } else if selected {
                SELECTED_HOVER
            } else {
                BUTTON_HOVER
            }
        } else if selected {
            SELECTED
        } else if primary {
            ACCENT
        } else {
            BUTTON
        };
        background.0 = color;
        border.set_all(if primary || selected {
            if hovered.get() { INK } else { ACCENT }
        } else if hovered.get() {
            ACCENT
        } else {
            CARD_BORDER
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
            .insert_resource(MenuPreviews::default())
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
    fn grid_choices_advance_through_vehicle_map_and_review() {
        let catalog = ContentCatalog::load().unwrap();
        let vehicle_id = catalog.vehicles[0].id.clone();
        let map_id = catalog.maps[0].id.clone();
        let selection = FreeRoamSelection::new(&catalog);
        let mut app = App::new();
        app.insert_resource(catalog)
            .insert_resource(selection)
            .insert_resource(MenuState {
                screen: MenuScreen::FreeRoam,
                start_requested: false,
            })
            .insert_resource(MenuPreviews::default())
            .add_observer(handle_menu_activation);

        let vehicle = app
            .world_mut()
            .spawn((
                Button,
                MenuAction::ChooseVehicle,
                MenuItem::Vehicle(vehicle_id),
            ))
            .id();
        app.world_mut()
            .commands()
            .trigger(Activate { entity: vehicle });
        app.finish();
        app.cleanup();
        app.update();
        assert_eq!(
            app.world().resource::<MenuState>().screen,
            MenuScreen::FreeRoamMap
        );

        let map = app
            .world_mut()
            .spawn((Button, MenuAction::ChooseTrack, MenuItem::Map(map_id)))
            .id();
        app.world_mut().commands().trigger(Activate { entity: map });
        app.update();
        assert_eq!(
            app.world().resource::<MenuState>().screen,
            MenuScreen::FreeRoamReview
        );
    }

    #[test]
    fn menu_screen_names_are_stable_for_control_status() {
        assert_eq!(MenuScreen::Main.as_str(), "main");
        assert_eq!(MenuScreen::FreeRoam.as_str(), "free_roam");
        assert_eq!(MenuScreen::FreeRoamMap.as_str(), "free_roam_map");
        assert_eq!(MenuScreen::FreeRoamReview.as_str(), "free_roam_review");
        assert_eq!(MenuScreen::Playing.as_str(), "playing");
    }
}
