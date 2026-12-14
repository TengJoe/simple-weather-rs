/*
 * Copyright 2026 Joey Deng
 * Adapted from SimpleWeather (https://github.com/romanlefler/SimpleWeather),
 * licensed under GNU GPL v3.0 or later.
 */
import Cairo from 'gi://cairo';
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as MessageTray from 'resource:///org/gnome/shell/ui/messageTray.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {
    adaptAccentForTheme,
    buildMetricRows,
    computeHeroBackdrop,
    computePopoverPlan,
    computeRenderKey,
    computeSparkline,
    computeSparklineCurves,
    layoutSparkline,
    computeTempRangeBar,
    formatCityName,
    formatDayLabel,
    formatDaylightDuration,
    formatOfficialWarningBanner,
    formatPillParts,
    formatSyncLabel,
    formatTemp,
    formatWeatherAdvisory,
    getUiStrings,
    iconColorClass,
    isSnapshotStale,
    pickHourlySlots,
    resolveLanguage,
    tempZoneColorSmooth,
    translateCondition,
} from './lib/weatherHelpers.js';

const CACHE_REL = ['simple-weather-rs', 'weather.json'];
const DEFAULT_WEATHERCTL_PATH = GLib.build_filenamev([
    GLib.get_home_dir(),
    '.local',
    'libexec',
    'simple-weather-rs',
    'weatherctl',
]);

/**
 * Resolve `weatherctl` across Linux packaging layouts:
 * explicit env override, user libexec/bin, $PATH (Cargo/AUR/Fedora/Nix), or system libexec/lib.
 */
function resolveWeatherctlPath() {
    const envBin = GLib.getenv('WEATHERCTL_BIN');
    const candidates = [
        envBin || null,
        DEFAULT_WEATHERCTL_PATH,
        GLib.build_filenamev([GLib.get_home_dir(), '.local', 'bin', 'weatherctl']),
        GLib.find_program_in_path('weatherctl'),
        '/usr/libexec/simple-weather-rs/weatherctl',
        '/usr/lib/simple-weather-rs/weatherctl',
    ];
    for (const p of candidates) {
        if (p && GLib.file_test(p, GLib.FileTest.IS_EXECUTABLE))
            return p;
    }
    return null;
}
const STALE_SECONDS = 900; // 15 min

// Highest cache schema this build understands.
const SUPPORTED_SCHEMA_VERSION = 2;

function getCachePath() {
    return GLib.build_filenamev([GLib.get_user_cache_dir(), ...CACHE_REL]);
}

const ALL_ICON_CLASSES = [
    'sw-ico-sun',
    'sw-ico-night',
    'sw-ico-partly',
    'sw-ico-cloud',
    'sw-ico-rain',
    'sw-ico-snow',
    'sw-ico-storm',
    'sw-ico-fog',
];

function setSingleClass(actor, allClasses, activeClass) {
    for (const c of allClasses)
        actor.remove_style_class_name(c);
    if (activeClass)
        actor.add_style_class_name(activeClass);
}

// Scale bounds for the em-based UI. The upper bound is deliberately loose:
// at 2.0 the popover is ~1835px wide, which still fits a 2560px screen. The
// old 1.5 cap silently stopped the UI from growing past an 18pt-equivalent
// system font. Screen HiDPI scaling is NOT handled here: mutter/Clutter
// applies St.ThemeContext.scale-factor in the render path already, so
// multiplying it again would double-scale. Only text-scaling-factor and the
// font-name point size are ours to apply.
const UI_SCALE_MIN = 0.6;
const UI_SCALE_MAX = 2.0;

// Popover body is DECOUPLED from the system font: it renders at a fixed
// BODY_BASE_PX regardless of the user's system font size, so a large system
// font can never overflow the fixed two-column grid. Only the top-bar pill
// follows the system font.
const BODY_BASE_PX = 14;

// Sparkline geometry.
const SPARK_HEIGHT = 30;
const SPARK_PAD = 5;

const WeatherPanelButton = GObject.registerClass(
class WeatherPanelButton extends PanelMenu.Button {
    _init(settings, extPath, onOpenPrefs, onLocateRequest, onRefreshRequest, onSelectLocation) {
        super._init(0.5, 'SimpleWeather RS');
        this.add_style_class_name('sw-panel-btn');
        this._settings = settings;
        this._extPath = extPath;
        this._iconCache = new Map();
        this._onOpenPrefs = onOpenPrefs;
        this._onLocateRequest = onLocateRequest;
        this._onRefreshRequest = onRefreshRequest;
        this._onSelectLocation = onSelectLocation;
        this._snap = null;
        this._lastRenderKey = '';
        this._lastLayoutKey = '';
        this._lastWarningSig = '';
        this._warningExpanded = false;
        this._uiScale = 1;
        // null means "nothing rendered yet": the first paint must not run the
        // icon cross-fade, only an actual change of condition should.
        this._lastHeroIcon = null;
        this._barFills = [];
        this._motionHandler = 0;
        this._motionHandler2 = 0;

        // GNOME Shell 51 handles panel clicks with a Clutter.ClickGesture (required_button = 0).
        // Restrict the default menu-toggle gesture to primary click so middle-click triggers
        // a truly silent manual refresh without opening the popover.
        if (this._clickGesture?.set_required_button && Clutter.ClickGesture) {
            this._clickGesture.set_required_button(Clutter.BUTTON_PRIMARY);
            const middleClick = new Clutter.ClickGesture({
                required_button: Clutter.BUTTON_MIDDLE,
                recognize_on_press: true,
            });
            middleClick.connect('recognize', () => this._onRefreshRequest?.());
            this.add_action(middleClick);
        } else {
            this.connect('button-press-event', (_actor, event) => {
                if (event.get_button() === Clutter.BUTTON_MIDDLE && this._onRefreshRequest) {
                    this._onRefreshRequest();
                    return Clutter.EVENT_STOP;
                }
                return Clutter.EVENT_PROPAGATE;
            });
        }

        // Top-bar capsule pill
        const pill = new St.BoxLayout({
            style_class: 'sw-panel-pill sw-panel-capsule',
            y_expand: false,
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._panelCity = new St.Label({
            style_class: 'sw-panel-city',
            text: '',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._panelCity.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._panelCity.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;

        this._panelIcon = new St.Icon({
            style_class: 'system-status-icon sw-panel-icon',
            icon_name: 'weather-few-clouds-symbolic',
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._panelTemp = new St.Label({
            style_class: 'sw-panel-temp',
            text: '--°',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._panelTemp.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._panelTemp.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;

        this._panelCond = new St.Label({
            style_class: 'sw-panel-cond',
            text: '',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._panelCond.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._panelCond.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;

        pill.add_child(this._panelCity);
        pill.add_child(this._panelIcon);
        pill.add_child(this._panelTemp);
        pill.add_child(this._panelCond);
        this.add_child(pill);

        this.menu.box.add_style_class_name('sw-popover-box');

        const contentItem = new PopupMenu.PopupBaseMenuItem({
            reactive: false,
            can_focus: false,
            style_class: 'sw-popover-item',
        });
        this.menu.addMenuItem(contentItem);

        this._root = new St.BoxLayout({
            style_class: 'sw-popover-root',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        contentItem.add_child(this._root);

        this._buildSkeleton();
    }

    _buildSkeleton() {
        // 1. Header capsule bar
        const headerRow = new St.BoxLayout({
            style_class: 'sw-header-row',
            x_expand: true,
        });
        const titleLeft = new St.BoxLayout({
            style_class: 'sw-header-left',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const cityCapsule = new St.BoxLayout({
            style_class: 'sw-city-capsule',
            y_align: Clutter.ActorAlign.CENTER,
        });
        const initStr = getUiStrings(this._activeLang());
        this._cityPin = new St.Icon({
            style_class: 'sw-city-pin',
            icon_name: 'mark-location-symbolic',
            y_align: Clutter.ActorAlign.CENTER,
        });
        cityCapsule.add_child(this._cityPin);
        this._cityLabel = new St.Label({
            style_class: 'sw-city-title',
            text: initStr.defaultCity,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._cityLabel.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        cityCapsule.add_child(this._cityLabel);

        this._obsLabel = new St.Label({
            style_class: 'sw-obs-pill',
            text: initStr.preparing,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._obsLabel.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._obsBtn = new St.Button({
            style_class: 'sw-obs-btn',
            can_focus: true,
            accessible_name: initStr.a11yRefresh,
            y_align: Clutter.ActorAlign.CENTER,
            child: this._obsLabel,
        });
        this._obsBtn.connect('clicked', () => {
            if (this._onRefreshRequest)
                this._onRefreshRequest();
        });

        titleLeft.add_child(cityCapsule);
        titleLeft.add_child(this._obsBtn);

        const btnGroup = new St.BoxLayout({
            style_class: 'sw-header-actions',
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._locateIcon = new St.Icon({
            style_class: 'sw-btn-ico',
            icon_name: 'find-location-symbolic',
            icon_size: 15,
        });
        this._locateBtn = new St.Button({
            style_class: 'sw-icon-btn',
            can_focus: true,
            accessible_name: initStr.a11yLocate,
            y_align: Clutter.ActorAlign.CENTER,
            child: this._locateIcon,
        });
        this._locateBtn.connect('clicked', () => {
            if (this._onLocateRequest)
                this._onLocateRequest();
        });

        this._settingsIcon = new St.Icon({
            style_class: 'sw-btn-ico',
            icon_name: 'preferences-system-symbolic',
            icon_size: 15,
        });
        this._settingsBtn = new St.Button({
            style_class: 'sw-icon-btn',
            can_focus: true,
            accessible_name: initStr.a11yPrefs,
            y_align: Clutter.ActorAlign.CENTER,
            child: this._settingsIcon,
        });
        this._settingsBtn.connect('clicked', () => {
            this.menu.close();
            if (this._onOpenPrefs)
                this._onOpenPrefs();
        });

        btnGroup.add_child(this._locateBtn);
        btnGroup.add_child(this._settingsBtn);

        headerRow.add_child(titleLeft);
        headerRow.add_child(btnGroup);
        this._root.add_child(headerRow);

        // Saved-locations quick switcher strip (auto-hidden when < 2 bookmarks)
        this._locStrip = new St.BoxLayout({
            style_class: 'sw-loc-strip',
            x_expand: true,
            visible: false,
        });
        this._root.add_child(this._locStrip);

        // Official meteorological warning banner (auto-hidden when no active warnings)
        const warningInner = new St.BoxLayout({
            style_class: 'sw-warning-inner',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        const warningTop = new St.BoxLayout({
            style_class: 'sw-warning-top',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._warningIcon = new St.Icon({
            style_class: 'sw-warning-ico',
            icon_name: 'dialog-warning-symbolic',
            icon_size: 16,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._warningBadge = new St.Label({
            style_class: 'sw-warning-badge',
            text: '',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._warningBadge.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._warningBadge.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
        this._warningHeadline = new St.Label({
            style_class: 'sw-warning-headline',
            text: '',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._warningHeadline.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._warningHeadline.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        this._warningExtra = new St.Label({
            style_class: 'sw-warning-extra',
            text: '',
            y_align: Clutter.ActorAlign.CENTER,
            visible: false,
        });
        this._warningExtra.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._warningChevron = new St.Icon({
            style_class: 'sw-warning-chevron',
            icon_name: 'pan-down-symbolic',
            icon_size: 14,
            y_align: Clutter.ActorAlign.CENTER,
            visible: false,
        });
        warningTop.add_child(this._warningIcon);
        warningTop.add_child(this._warningBadge);
        warningTop.add_child(this._warningHeadline);
        warningTop.add_child(this._warningExtra);
        warningTop.add_child(this._warningChevron);

        this._warningDetailBox = new St.BoxLayout({
            style_class: 'sw-warning-detail-box',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
            visible: false,
        });
        this._warningMeta = new St.Label({
            style_class: 'sw-warning-meta',
            text: '',
            visible: false,
        });
        this._warningDetail = new St.Label({
            style_class: 'sw-warning-detail',
            text: '',
            visible: false,
        });
        this._warningDetail.clutter_text.line_wrap = true;
        this._warningDetail.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
        this._warningDetail.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
        this._warningDetailBox.add_child(this._warningMeta);
        this._warningDetailBox.add_child(this._warningDetail);

        warningInner.add_child(warningTop);
        warningInner.add_child(this._warningDetailBox);

        this._warningBanner = new St.Button({
            style_class: 'sw-warning-banner',
            can_focus: true,
            track_hover: true,
            x_expand: true,
            visible: false,
            child: warningInner,
        });
        this._warningBanner.connect('clicked', () => {
            if (!this._warningDetail.visible && !this._warningMeta.visible)
                return;
            this._warningExpanded = !this._warningExpanded;
            this._warningDetailBox.visible = this._warningExpanded;
            this._warningChevron.icon_name = this._warningExpanded
                ? 'pan-up-symbolic'
                : 'pan-down-symbolic';
        });
        this._root.add_child(this._warningBanner);

        // 2x2 cross-aligned desktop grid (Row 0: Hero | Hourly, Row 1: Metrics | Daily)
        const bodyGridLayout = new Clutter.GridLayout({
            column_spacing: 10,
            row_spacing: 10,
        });
        this._bodyCols = new St.Widget({
            style_class: 'sw-body-cols',
            layout_manager: bodyGridLayout,
            x_expand: true,
        });
        this._root.add_child(this._bodyCols);

        // 2. Hero Weather Card (Row 0 Left — spacious SVG + temperature + divider metadata)
        this._heroCard = new St.BoxLayout({
            style_class: 'sw-card sw-hero-card sw-col-left-card',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        this._heroMain = new St.BoxLayout({
            style_class: 'sw-hero-main',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
            y_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const heroMain = this._heroMain;
        const heroLeftCluster = new St.BoxLayout({
            style_class: 'sw-hero-left',
            x_expand: true,
            x_align: Clutter.ActorAlign.START,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._heroIcon = new St.Icon({
            style_class: 'sw-hero-icon',
            icon_name: 'weather-few-clouds-symbolic',
            icon_size: Math.round(80 * this._uiScale),
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._heroIcon.set_pivot_point(0.5, 0.5);
        const heroTop = new St.BoxLayout({
            style_class: 'sw-hero-top',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
            x_align: Clutter.ActorAlign.END,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._heroTemp = new St.Label({
            style_class: 'sw-hero-temp',
            text: '--°',
            x_align: Clutter.ActorAlign.END,
        });
        this._heroTemp.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        this._heroCond = new St.Label({
            style_class: 'sw-hero-cond',
            text: '',
            x_align: Clutter.ActorAlign.END,
        });
        this._heroCond.clutter_text.y_align = Clutter.ActorAlign.CENTER;
        heroTop.add_child(this._heroTemp);
        heroTop.add_child(this._heroCond);
        heroLeftCluster.add_child(this._heroIcon);
        heroLeftCluster.add_child(heroTop);

        this._heroPills = new St.BoxLayout({
            style_class: 'sw-hero-pills',
            orientation: Clutter.Orientation.HORIZONTAL,
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._pillRange = new St.Label({
            style_class: 'sw-mini-capsule',
            text: '',
            x_expand: true,
            x_align: Clutter.ActorAlign.START,
        });
        this._pillFeels = new St.Label({
            style_class: 'sw-mini-capsule',
            text: '',
            x_align: Clutter.ActorAlign.END,
        });
        this._heroPills.add_child(this._pillRange);
        this._heroPills.add_child(this._pillFeels);

        // Merged context footer: Sunrise/Sunset + Daylight Duration + Actionable Advisory
        const heroFooter = new St.BoxLayout({
            style_class: 'sw-hero-footer',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        const heroContextRow = new St.BoxLayout({
            style_class: 'sw-hero-context',
            orientation: Clutter.Orientation.HORIZONTAL,
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const sunBox = new St.BoxLayout({
            style_class: 'sw-hero-meta-chip',
            x_expand: true,
            x_align: Clutter.ActorAlign.START,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._heroSunIcon = new St.Icon({
            style_class: 'sw-hero-meta-ico sw-hero-sun-ico',
            icon_name: 'daytime-sunrise-symbolic',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._heroSunLbl = new St.Label({
            style_class: 'sw-hero-meta-txt',
            text: '--:--–--:--',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._heroSunLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
        sunBox.add_child(this._heroSunIcon);
        sunBox.add_child(this._heroSunLbl);

        this._heroDaylightLbl = new St.Label({
            style_class: 'sw-hero-meta-txt',
            text: '',
            x_align: Clutter.ActorAlign.END,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._heroDaylightLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;

        heroContextRow.add_child(sunBox);
        heroContextRow.add_child(this._heroDaylightLbl);

        this._heroAdvisory = new St.Label({
            style_class: 'sw-hero-advisory',
            text: '',
            x_align: Clutter.ActorAlign.START,
            visible: false,
        });
        this._heroAdvisory.clutter_text.ellipsize = Pango.EllipsizeMode.END;

        heroFooter.add_child(heroContextRow);
        heroFooter.add_child(this._heroAdvisory);

        heroMain.add_child(heroLeftCluster);
        heroMain.add_child(this._heroPills);
        heroMain.add_child(heroFooter);
        this._heroCard.add_child(heroMain);
        bodyGridLayout.attach(this._heroCard, 0, 0, 1, 1);

        // 3. ONE Unified Metrics Frame (Row 1 Left — 100% bar-equipped ratio metrics)
        this._metricsFrame = new St.BoxLayout({
            style_class: 'sw-card sw-section-card sw-metrics-frame sw-col-left-card',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        this._metricsHeader = new St.Label({
            style_class: 'sw-section-header',
            text: getUiStrings(this._activeLang()).metricsTitle,
        });
        this._metricsFrame.add_child(this._metricsHeader);
        const metricsLayout = new Clutter.GridLayout({
            column_spacing: 0,
            row_spacing: 0,
            column_homogeneous: true,
            row_homogeneous: true,
        });
        this._metricsGrid = new St.Widget({
            style_class: 'sw-metrics-grid',
            layout_manager: metricsLayout,
            x_expand: true,
        });
        this._metricsFrame.add_child(this._metricsGrid);
        bodyGridLayout.attach(this._metricsFrame, 0, 1, 1, 1);

        // 4. Hourly forecast capsule card (Row 0 Right)
        this._hourlySection = new St.BoxLayout({
            style_class: 'sw-card sw-section-card sw-col-right-card',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        this._hourlyHeader = new St.Label({
            style_class: 'sw-section-header',
            text: getUiStrings(this._activeLang()).hourlyTitle,
        });
        this._hourlySection.add_child(this._hourlyHeader);
        this._hourlyBody = new St.BoxLayout({
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
            y_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const hourlyLayout = new Clutter.GridLayout({
            column_spacing: 4,
            row_spacing: 4,
            column_homogeneous: true,
        });
        this._hourlyGrid = new St.Widget({
            style_class: 'sw-hourly-grid',
            layout_manager: hourlyLayout,
            x_expand: true,
        });
        this._hourlyBody.add_child(this._hourlyGrid);

        // Temperature sparkline under the hourly slots.
        this._sparkArea = new St.DrawingArea({
            style_class: 'sw-hourly-spark',
            x_expand: true,
            y_expand: false,
        });
        this._sparkArea.set_height(SPARK_HEIGHT);
        this._sparkData = null;
        this._sparkGap = 0;
        this._sparkArea.connect('repaint', () => this._paintSparkline());
        this._hourlyBody.add_child(this._sparkArea);
        this._hourlySection.add_child(this._hourlyBody);

        bodyGridLayout.attach(this._hourlySection, 1, 0, 1, 1);

        // 5. 7-day forecast capsule card (Row 1 Right)
        this._dailySection = new St.BoxLayout({
            style_class: 'sw-card sw-section-card sw-col-right-card',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        this._dailyHeader = new St.Label({
            style_class: 'sw-section-header',
            text: getUiStrings(this._activeLang()).dailyTitle,
        });
        this._dailySection.add_child(this._dailyHeader);
        this._dailyBox = new St.BoxLayout({
            style_class: 'sw-daily-list',
            orientation: Clutter.Orientation.VERTICAL,
            x_expand: true,
        });
        this._dailySection.add_child(this._dailyBox);
        bodyGridLayout.attach(this._dailySection, 1, 1, 1, 1);
    }

    _activeLang() {
        const pref = this._settings?.get_string('ui-language') ?? 'auto';
        const hint = GLib.get_language_names?.().join(',') ?? '';
        return resolveLanguage(pref, hint);
    }

    _applyWeatherIcon(actor, iconName) {
        const stem = (iconName || 'weather-few-clouds-symbolic').replace(/-symbolic$/, '');
        let gicon = this._iconCache.get(stem);
        if (gicon === undefined) {
            const svgPath = this._extPath
                ? GLib.build_filenamev([this._extPath, 'icons', `${stem}.svg`])
                : null;
            if (svgPath && GLib.file_test(svgPath, GLib.FileTest.EXISTS)) {
                gicon = new Gio.FileIcon({file: Gio.File.new_for_path(svgPath)});
            } else {
                gicon = null;
            }
            this._iconCache.set(stem, gicon);
        }

        if (gicon) {
            setSingleClass(actor, ALL_ICON_CLASSES, null);
            actor.gicon = gicon;
        } else {
            actor.icon_name = iconName || 'weather-few-clouds-symbolic';
            setSingleClass(actor, ALL_ICON_CLASSES, iconColorClass(iconName));
        }
    }

    /**
     * The hero icon renders statically.
     *
     * This used to run two perpetual transitions — a 2400ms float and a
     * 2800ms pulse — for as long as the popover stayed open. Two motions on
     * one actor read as jitter, it burned GPU continuously (the fans were
     * audible), and a transition outliving its actor is a use-after-free
     * candidate. Motion now only happens on value changes, via _runIconSwap().
     */
    setHeroAnimation(active) {
        if (!this._heroIcon)
            return;
        this._heroIcon.remove_all_transitions();
        this._heroIcon.translation_y = 0;
        this._heroIcon.scale_x = 1;
        this._heroIcon.scale_y = 1;
    }

    /**
     * Paint the hourly temperature sparkline.
     *
     * Method names are camelCase: GJS's Cairo bindings rename every C
     * function, so set_line_width would throw "not a function" (this crashed
     * the shell once). $dispose() is required before returning, or every
     * repaint leaks a Cairo context.
     * See https://gnome.pages.gitlab.gnome.org/gnome-shell/st/method.DrawingArea.get_context.html
     */
    _paintSparkline() {
        if (!this._sparkData)
            return;
        const [w, h] = this._sparkArea.get_surface_size();
        if (w <= 0 || h <= 0)
            return;

        const layout = layoutSparkline(this._sparkData, w, h, SPARK_PAD, this._sparkGap ?? 0);
        if (!layout || layout.points.length < 2)
            return;

        const pts = layout.points;
        const curves = computeSparklineCurves(pts, SPARK_PAD, h - SPARK_PAD);
        if (curves.length === 0)
            return;

        const cr = this._sparkArea.get_context();
        if (!cr)
            return;
        try {
            const hexToRgb = hex => [
                parseInt(hex.slice(1, 3), 16) / 255,
                parseInt(hex.slice(3, 5), 16) / 255,
                parseInt(hex.slice(5, 7), 16) / 255,
            ];

            // 1. Soft vertical thermal area wash under the smooth Bezier curve
            const avgTemp = (layout.min + layout.max) / 2;
            const [ar, ag, ab] = hexToRgb(tempZoneColorSmooth(avgTemp));
            const areaGrad = new Cairo.LinearGradient(0, SPARK_PAD, 0, h);
            areaGrad.addColorStopRGBA(0, ar, ag, ab, 0.22);
            areaGrad.addColorStopRGBA(1, ar, ag, ab, 0.0);

            cr.moveTo(pts[0].x, pts[0].y);
            for (const seg of curves)
                cr.curveTo(seg.cp1.x, seg.cp1.y, seg.cp2.x, seg.cp2.y, seg.to.x, seg.to.y);
            cr.lineTo(pts[pts.length - 1].x, h);
            cr.lineTo(pts[0].x, h);
            cr.closePath();
            cr.setSource(areaGrad);
            cr.fill();

            // 2. Smooth temperature-coloured Bezier stroke
            cr.setLineWidth(2.2);
            cr.setLineJoin(Cairo.LineJoin.ROUND);
            cr.setLineCap(Cairo.LineCap.ROUND);
            for (const seg of curves) {
                const midY = (seg.from.y + seg.to.y) / 2;
                const t = 1 - (midY - SPARK_PAD) / Math.max(1, h - SPARK_PAD * 2);
                const tempC = layout.min + Math.min(1, Math.max(0, t)) * (layout.max - layout.min);
                const [r, g, b] = hexToRgb(tempZoneColorSmooth(tempC));
                cr.setSourceRGBA(r, g, b, 0.94);
                cr.moveTo(seg.from.x, seg.from.y);
                cr.curveTo(seg.cp1.x, seg.cp1.y, seg.cp2.x, seg.cp2.y, seg.to.x, seg.to.y);
                cr.stroke();
            }

            // 3. Highlight dot on current hour ("Now") and subtle dot on peak temp
            const pNow = pts[0];
            const isLight = this._isLightTheme();
            const [nr, ng, nb] = hexToRgb(tempZoneColorSmooth(this._sparkData.temps[0]));
            cr.setSourceRGBA(nr, ng, nb, isLight ? 0.36 : 0.30);
            cr.arc(pNow.x, pNow.y, 4.8, 0, Math.PI * 2);
            cr.fill();
            cr.setSourceRGBA(1, 1, 1, 0.96);
            cr.arc(pNow.x, pNow.y, 2.4, 0, Math.PI * 2);
            cr.fill();
            if (isLight) {
                cr.setLineWidth(1.3);
                cr.setSourceRGBA(nr * 0.72, ng * 0.72, nb * 0.72, 0.95);
                cr.arc(pNow.x, pNow.y, 2.5, 0, Math.PI * 2);
                cr.stroke();
            }

            if (layout.max > layout.min) {
                const peakIdx = this._sparkData.temps.indexOf(layout.max);
                if (peakIdx > 0 && peakIdx < pts.length) {
                    const pPeak = pts[peakIdx];
                    const [pr, pg, pb] = hexToRgb(tempZoneColorSmooth(layout.max));
                    cr.setSourceRGBA(pr, pg, pb, 0.95);
                    cr.arc(pPeak.x, pPeak.y, 2.2, 0, Math.PI * 2);
                    cr.fill();
                }
            }
        } finally {
            cr.$dispose();
        }
    }

    _motionAllowed() {
        const settings = St.Settings.get();
        // Feature-detect across GNOME 46–51: get_reduced_motion/St.ReducedMotion landed in 50/51.
        const animEnabled = typeof settings.get_enable_animations === 'function'
            ? settings.get_enable_animations()
            : settings.enable_animations !== false;
        if (animEnabled === false)
            return false;
        if (typeof settings.get_reduced_motion === 'function' && St.ReducedMotion)
            return settings.get_reduced_motion() !== St.ReducedMotion.REDUCE;
        return true;
    }

    /**
     * Toggle the CSS transition off when the user asks for reduced motion.
     * St CSS has no prefers-reduced-motion media query.
     */
    _applyMotionGate() {
        if (!this._root)
            return;
        if (this._motionAllowed()) {
            this._root.remove_style_class_name('sw-motion-off');
        } else {
            this._root.add_style_class_name('sw-motion-off');
            this._resetEnterMotion();
        }
    }

    _isLightTheme() {
        if (typeof Main.getStyleVariant === 'function')
            return Main.getStyleVariant() === 'light';
        const settings = St.Settings.get();
        if (St.SystemColorScheme && 'color_scheme' in settings)
            return settings.color_scheme === St.SystemColorScheme.PREFER_LIGHT;
        return false;
    }

    _watchMotionPreference() {
        const settings = St.Settings.get();
        const hasProp = name => Boolean(
            settings.constructor?.find_property?.(name)
            ?? GObject.Object.find_property?.(settings.constructor.$gtype, name)
        );
        if (hasProp('reduced-motion'))
            this._motionHandler = settings.connect('notify::reduced-motion', () => this._applyMotionGate());
        if (hasProp('enable-animations'))
            this._motionHandler2 = settings.connect('notify::enable-animations', () => this._applyMotionGate());
        if (hasProp('color-scheme'))
            this._colorSchemeHandler = settings.connect('notify::color-scheme', () => this.rerender());
        if (hasProp('shell-color-scheme'))
            this._shellColorSchemeHandler = settings.connect('notify::shell-color-scheme', () => this.rerender());
        const themeCtx = St.ThemeContext.get_for_stage(global.stage);
        if (themeCtx)
            this._themeContextHandler = themeCtx.connect('changed', () => this.rerender());
        this._applyMotionGate();
    }

    _unwatchMotionPreference() {
        const settings = St.Settings.get();
        if (this._motionHandler) {
            settings.disconnect(this._motionHandler);
            this._motionHandler = 0;
        }
        if (this._motionHandler2) {
            settings.disconnect(this._motionHandler2);
            this._motionHandler2 = 0;
        }
        if (this._colorSchemeHandler) {
            settings.disconnect(this._colorSchemeHandler);
            this._colorSchemeHandler = 0;
        }
        if (this._shellColorSchemeHandler) {
            settings.disconnect(this._shellColorSchemeHandler);
            this._shellColorSchemeHandler = 0;
        }
        if (this._themeContextHandler) {
            St.ThemeContext.get_for_stage(global.stage)?.disconnect(this._themeContextHandler);
            this._themeContextHandler = 0;
        }
    }

    /**
     * Ease the reading-driven elements after a re-render. Only value changes
     * animate; everything is gated on reduced-motion.
     */
    _runDataMotion() {
        if (!this._motionAllowed())
            return;

        for (const {actor, ratio} of this._barFills ?? []) {
            actor.remove_all_transitions();
            actor.scale_x = 0;
            actor.ease({
                scale_x: ratio,
                duration: 350,
                mode: Clutter.AnimationMode.EASE_OUT_CUBIC,
            });
        }

    }

    /**
     * Cancel any in-flight card enter transitions and restore full opacity /
     * zero translation so closing mid-stagger or enabling reduced motion can
     * never strand a card invisible.
     */
    _resetEnterMotion() {
        const cards = [
            this._heroCard,
            this._metricsFrame,
            this._hourlySection,
            this._dailySection,
        ];
        for (const card of cards) {
            if (!card)
                continue;
            card.remove_all_transitions();
            card.opacity = 255;
            card.translation_y = 0;
        }
    }

    /**
     * Stagger the cards in when the popover opens: 100ms apart, 12px of
     * travel, 300ms each, ease-out; movement only.
     */
    _runEnterMotion() {
        if (!this._motionAllowed()) {
            this._resetEnterMotion();
            return;
        }
        const cards = [
            this._heroCard,
            this._metricsFrame,
            this._hourlySection,
            this._dailySection,
        ].filter(c => c && c.visible);

        cards.forEach((card, i) => {
            card.remove_all_transitions();
            card.opacity = 0;
            card.translation_y = 12;
            card.ease({
                opacity: 255,
                translation_y: 0,
                duration: 300,
                delay: i * 100,
                mode: Clutter.AnimationMode.EASE_OUT_CUBIC,
            });
        });
    }

    /**
     * Cross-fade the hero icon when the weather condition changes:
     * scale 0.25 -> 1, opacity 0 -> 1.
     */
    _runIconSwap(actor) {
        if (!actor || !this._motionAllowed())
            return;
        actor.remove_all_transitions();
        actor.set_pivot_point(0.5, 0.5);
        actor.opacity = 0;
        actor.scale_x = 0.25;
        actor.scale_y = 0.25;
        actor.ease({
            opacity: 255,
            scale_x: 1,
            scale_y: 1,
            duration: 300,
            mode: Clutter.AnimationMode.EASE_OUT_CUBIC,
        });
    }

    setUiScale(px) {
        // Top bar follows the system font; the popover body does not.
        const panelScale = Math.max(UI_SCALE_MIN, Math.min(UI_SCALE_MAX, px / 16));
        const bodyScale = BODY_BASE_PX / 16;
        const bodyScaleChanged = this._uiScale !== bodyScale;
        this._uiScale = bodyScale;

        this.set_style(`font-size: ${px.toFixed(2)}px`);
        if (this._root)
            this._root.set_style(`font-size: ${BODY_BASE_PX}px`);

        if (this._panelIcon)
            this._panelIcon.icon_size = Math.round(19 * panelScale);

        // Everything below lives inside the popover body.
        if (this._locateIcon)
            this._locateIcon.icon_size = Math.round(20 * bodyScale);
        if (this._settingsIcon)
            this._settingsIcon.icon_size = Math.round(20 * bodyScale);
        if (this._heroIcon)
            this._heroIcon.icon_size = Math.round(80 * bodyScale);

        if (this._bodyCols?.layout_manager) {
            const crossGap = Math.round(BODY_BASE_PX * 0.7143);
            this._bodyCols.layout_manager.column_spacing = crossGap;
            this._bodyCols.layout_manager.row_spacing = crossGap;
        }
        if (this._metricsGrid?.layout_manager)
            this._metricsGrid.layout_manager.row_spacing = Math.max(2, Math.round(6 * bodyScale));
        if (this._hourlyGrid?.layout_manager) {
            const gap = Math.max(1, Math.round(5 * bodyScale));
            this._hourlyGrid.layout_manager.column_spacing = gap;
            this._hourlyGrid.layout_manager.row_spacing = gap;
        }

        if (bodyScaleChanged && this._snap)
            this.rerender();
    }

    setRefreshing(active, statusText = null, errorText = null) {
        const str = getUiStrings(this._activeLang());
        if (!this._locateBtn)
            return;
        this._locateBtn.reactive = !active;
        if (this._obsBtn)
            this._obsBtn.reactive = !active;
        if (this._locStrip) {
            for (const chip of this._locStrip.get_children()) {
                if (!chip.has_style_class_name('sw-loc-chip-active'))
                    chip.reactive = !active;
            }
        }
        if (active) {
            this._locateBtn.opacity = 140;
            if (this._locateIcon)
                this._locateIcon.icon_name = 'content-loading-symbolic';
            this._obsLabel.remove_style_class_name('sw-obs-stale');
            this._obsLabel.text = statusText || str.refreshing;
        } else {
            this._locateBtn.opacity = 255;
            if (this._locateIcon)
                this._locateIcon.icon_name = 'find-location-symbolic';
            if (errorText) {
                this._obsLabel.add_style_class_name('sw-obs-stale');
                this._obsLabel.text = errorText;
            } else if (this._snap) {
                this._updateObsLine(this._snap);
            }
        }
    }

    _updateObsLine(snap, lang = this._activeLang()) {
        const str = getUiStrings(lang);
        const base = formatSyncLabel({
            providerLabel: snap.provider_label,
            observedAt: snap.observed_at,
            fetchedAtUnix: snap.fetched_at_unix,
            includeSeconds: false,
            lang,
        });
        const stale = isSnapshotStale(snap.fetched_at_unix);
        if (stale) {
            this._obsLabel.add_style_class_name('sw-obs-stale');
            this._obsLabel.text = `${base} · ${str.staleSuffix}`;
        } else {
            this._obsLabel.remove_style_class_name('sw-obs-stale');
            this._obsLabel.text = base;
        }
    }

    hasRendered() {
        return this._lastRenderKey !== '';
    }

    rerender() {
        this._lastRenderKey = '';
        if (this._snap)
            this.updateFromSnapshot(this._snap);
    }

    updateFromSnapshot(snap) {
        this._snap = snap;
        const cur = snap?.current;
        if (!cur)
            return;

        const lang = this._activeLang();
        const str = getUiStrings(lang);
        const tUnit = this._settings.get_string('temp-unit');
        const wUnit = this._settings.get_string('wind-unit');
        const showPanelIcon = this._settings.get_boolean('show-panel-icon');
        const showPanelTemp = this._settings.get_boolean('show-panel-temp');
        const showPanelCond = this._settings.get_boolean('show-panel-condition');
        const showPanelCity = this._settings.get_boolean('show-panel-city');
        const showHero = this._settings.get_boolean('show-hero-section');
        const showMetrics = this._settings.get_boolean('show-metrics-section');
        const showHourly = this._settings.get_boolean('show-hourly-section');
        const hourlyCount = this._settings.get_int('hourly-count');
        const showDaily = this._settings.get_boolean('show-daily-section');
        const dailyCount = this._settings.get_int('daily-count');

        // Always refresh the lightweight sync/staleness label, then short-circuit
        // full actor reconstruction when neither snapshot nor settings changed.
        this._updateObsLine(snap, lang);
        const isLight = this._isLightTheme();
        const baseRenderKey = computeRenderKey(snap, {
            lang,
            tempUnit: tUnit,
            windUnit: wUnit,
            showPanelIcon,
            showPanelTemp,
            showPanelCond,
            showPanelCity,
            showHero,
            showMetrics,
            showHourly,
            hourlyCount,
            showDaily,
            dailyCount,
        }, this._uiScale);
        const renderKey = baseRenderKey ? `${baseRenderKey}|${isLight ? 'L' : 'D'}` : baseRenderKey;
        if (renderKey && renderKey === this._lastRenderKey)
            return;
        this._lastRenderKey = renderKey;

        this._obsBtn.accessible_name = str.a11yRefresh;
        this._locateBtn.accessible_name = str.a11yLocate;
        this._settingsBtn.accessible_name = str.a11yPrefs;
        this._metricsHeader.text = str.metricsTitle;
        this._hourlyHeader.text = str.hourlyTitle;
        this._dailyHeader.text = lang === 'en' ? `${dailyCount}-Day Forecast` : str.dailyTitle;

        const curIconName = cur.icon_name || 'weather-few-clouds-symbolic';
        const curCondText = translateCondition(cur.condition_text, cur.weather_code, curIconName, lang);

        const displayCity = formatCityName(snap, lang);

        // Top-bar pill customization
        const pillState = formatPillParts({
            city: displayCity,
            tempC: cur.temp_c,
            conditionText: curCondText,
            tempUnit: tUnit,
            showIcon: showPanelIcon,
            showTemp: showPanelTemp,
            showCond: showPanelCond,
            showCity: showPanelCity,
        });

        this._panelCity.text = pillState.cityText;
        this._panelCity.visible = pillState.showCity;
        this._applyWeatherIcon(this._panelIcon, curIconName);
        this._panelIcon.visible = pillState.showIcon;
        this._panelTemp.text = pillState.tempText;
        this._panelTemp.visible = pillState.showTemp;
        this._panelCond.text = pillState.condText;
        this._panelCond.visible = pillState.showCond;
        this.accessible_name = [displayCity, pillState.tempText, curCondText].filter(Boolean).join(' ');

        this._cityLabel.text = displayCity;

        // Hero section
        this._heroCard.visible = showHero;
        if (showHero) {
            const iconChanged = this._lastHeroIcon !== null && this._lastHeroIcon !== curIconName;
            this._lastHeroIcon = curIconName;
            this._applyWeatherIcon(this._heroIcon, curIconName);
            if (iconChanged)
                this._runIconSwap(this._heroIcon);

            // Weather-driven vertical sky gradient (safe horizontal/vertical only;
            // angled gradients crash libst's _st_theme_node_ensure_background).
            const backdrop = computeHeroBackdrop(cur);
            this._heroCard.set_style(
                `background-gradient-direction: ${backdrop.direction}; ` +
                `background-gradient-start: ${backdrop.start}; ` +
                `background-gradient-end: ${backdrop.end};`
            );

            this._heroTemp.text = formatTemp(cur.temp_c, tUnit);
            this._heroCond.text = curCondText;

            const today = snap.daily?.[0];
            if (today) {
                this._pillRange.text = `${str.tempRangePrefix} ${formatTemp(today.temp_min_c, tUnit)} ~ ${formatTemp(today.temp_max_c, tUnit)}`;
                this._pillRange.visible = true;
            } else {
                this._pillRange.visible = false;
            }
            this._pillFeels.text = `${str.feelsLike} ${formatTemp(cur.feels_like_c, tUnit)}`;

            const hasSun = Boolean(cur.sunrise || cur.sunset);
            this._heroSunLbl.text = hasSun ? `${cur.sunrise ?? '--:--'}–${cur.sunset ?? '--:--'}` : '--:--';
            const daylightText = formatDaylightDuration(cur.sunrise, cur.sunset, lang);
            this._heroDaylightLbl.text = daylightText;
            this._heroDaylightLbl.visible = daylightText.length > 0;

            const advisory = formatWeatherAdvisory(snap, wUnit, lang);
            this._heroAdvisory.text = advisory;
            this._heroAdvisory.visible = advisory.length > 0;
        }

        // Build metric rows & check non-empty hourly/daily slices BEFORE planning
        // columns so empty arrays or disabled toggles collapse cleanly with 0 voids.
        const builtMetrics = showMetrics
            ? buildMetricRows(cur, tUnit, wUnit, lang)
            : {ratioMetrics: [], textMetrics: [], metrics: []};
        const metrics = builtMetrics.metrics;
        const hourlySlots = showHourly ? pickHourlySlots(snap.hourly, hourlyCount) : [];
        const dailyRows = (showDaily && Array.isArray(snap.daily))
            ? snap.daily.slice(0, dailyCount)
            : [];
        const hasHourly = hourlySlots.length > 0;
        const hasDaily = dailyRows.length > 0;

        const plan = computePopoverPlan({
            hasHero: showHero,
            metricCount: metrics.length,
            hasHourly,
            hasDaily,
        });

        // Unified Metrics Grid (100% bar-equipped rows: [icon+name] ... [bar] [value])
        this._metricsGrid.destroy_all_children();
        this._barFills = [];

        if (!showMetrics || metrics.length === 0) {
            this._metricsFrame.visible = false;
        } else {
            this._metricsFrame.visible = true;
            const mLayout = this._metricsGrid.layout_manager;

            metrics.forEach(([title, val, iconName, barRatio, barColor, iconColor], idx) => {
                const cell = new St.BoxLayout({
                    style_class: 'sw-metric-item',
                    orientation: Clutter.Orientation.HORIZONTAL,
                    x_expand: true,
                    y_expand: false,
                    y_align: Clutter.ActorAlign.CENTER,
                });
                const headRow = new St.BoxLayout({
                    style_class: 'sw-metric-head',
                    x_expand: true,
                    y_align: Clutter.ActorAlign.CENTER,
                });
                const mIcon = new St.Icon({
                    style_class: 'sw-metric-ico',
                    icon_name: iconName,
                    y_align: Clutter.ActorAlign.CENTER,
                });
                const themedIconColor = adaptAccentForTheme(iconColor, isLight);
                const themedBarColor = adaptAccentForTheme(barColor, isLight);
                if (themedIconColor)
                    mIcon.set_style(`color: ${themedIconColor};`);
                headRow.add_child(mIcon);
                headRow.add_child(new St.Label({
                    style_class: 'sw-metric-label',
                    text: title,
                    y_align: Clutter.ActorAlign.CENTER,
                }));

                const valLbl = new St.Label({
                    style_class: 'sw-metric-value',
                    text: val,
                    x_align: Clutter.ActorAlign.END,
                    y_align: Clutter.ActorAlign.CENTER,
                });
                valLbl.clutter_text.ellipsize = Pango.EllipsizeMode.END;

                cell.add_child(headRow);

                const bar = new St.Widget({
                    style_class: 'sw-metric-bar',
                    y_align: Clutter.ActorAlign.CENTER,
                    layout_manager: new Clutter.BinLayout(),
                });
                const fill = new St.Widget({
                    style_class: 'sw-metric-bar-fill',
                    x_expand: true,
                    x_align: Clutter.ActorAlign.FILL,
                });
                fill.set_style(`background-color: ${themedBarColor};`);
                fill.set_pivot_point(0, 0.5);
                fill.scale_x = barRatio ?? 0;
                bar.add_child(fill);
                cell.add_child(bar);
                this._barFills.push({actor: fill, ratio: barRatio ?? 0});

                cell.add_child(valLbl);

                mLayout.attach(cell, 0, idx, 1, 1);
            });
        }

        // Hourly forecast card (8 vertical slots; first slot highlighted as "Now")
        this._hourlySection.visible = hasHourly;
        this._hourlyGrid.destroy_all_children();
        if (hasHourly) {
            const hLayout = this._hourlyGrid.layout_manager;
            const slots = hourlySlots;
            slots.forEach((fc, col) => {
                const fcIcon = fc.icon_name || 'weather-few-clouds-symbolic';
                const slotBox = new St.BoxLayout({
                    style_class: col === 0 ? 'sw-hourly-slot sw-hourly-slot-now' : 'sw-hourly-slot',
                    orientation: Clutter.Orientation.VERTICAL,
                    reactive: true,
                    track_hover: true,
                    x_expand: true,
                    y_align: Clutter.ActorAlign.FILL,
                });
                const tLbl = new St.Label({
                    style_class: 'sw-hourly-time',
                    text: fc.label ?? '',
                    x_align: Clutter.ActorAlign.CENTER,
                });
                const icon = new St.Icon({
                    style_class: 'sw-hourly-icon',
                    icon_name: fcIcon,
                    icon_size: Math.round(29 * this._uiScale),
                    x_align: Clutter.ActorAlign.CENTER,
                    x_expand: true,
                });
                this._applyWeatherIcon(icon, fcIcon);
                const tempLbl = new St.Label({
                    style_class: col === 0 ? 'sw-hourly-temp sw-hourly-temp-now' : 'sw-hourly-temp',
                    text: formatTemp(fc.temp_c, tUnit),
                    x_align: Clutter.ActorAlign.CENTER,
                });
                const probVal = fc.precip_prob_percent ?? 0;
                const probLbl = new St.Label({
                    style_class: 'sw-hourly-prob',
                    text: probVal >= 10 ? `${probVal}%` : '\u00A0',
                    x_align: Clutter.ActorAlign.CENTER,
                });
                tLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
                tempLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
                probLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;

                slotBox.add_child(tLbl);
                slotBox.add_child(icon);
                slotBox.add_child(tempLbl);
                slotBox.add_child(probLbl);
                hLayout.attach(slotBox, col, 0, 1, 1);
            });

            // Only the data is prepared here. Geometry is computed inside
            // the repaint handler from the canvas's real surface size,
            // because a width measured at render time does not match what
            // gets painted (that mismatch made the line cover just 68% of
            // the slots).
            this._sparkGap = this._hourlyGrid.layout_manager?.column_spacing ?? 0;
            this._sparkData = computeSparkline(slots);
            this._sparkArea.visible = this._sparkData !== null;
            this._sparkArea.queue_repaint();
        } else {
            this._sparkData = null;
            this._sparkArea.visible = false;
        }

        // Daily forecast card with adaptive thermal range bars
        this._dailySection.visible = hasDaily;
        this._dailyBox.destroy_all_children();
        if (hasDaily) {
            const days = dailyRows;
            let weekMin = Infinity;
            let weekMax = -Infinity;
            for (const d of days) {
                if (typeof d.temp_min_c === 'number' && Number.isFinite(d.temp_min_c) && d.temp_min_c < weekMin)
                    weekMin = d.temp_min_c;
                if (typeof d.temp_max_c === 'number' && Number.isFinite(d.temp_max_c) && d.temp_max_c > weekMax)
                    weekMax = d.temp_max_c;
            }
            if (!Number.isFinite(weekMin) || !Number.isFinite(weekMax)) {
                weekMin = 0;
                weekMax = 1;
            }
            const trackWidth = Math.round(123 * this._uiScale);

            days.forEach((d, idx) => {
                const dIcon = d.icon_name || 'weather-few-clouds-symbolic';
                const row = new St.BoxLayout({
                    style_class: idx === days.length - 1 ? 'sw-daily-row sw-daily-last' : 'sw-daily-row',
                    reactive: true,
                    track_hover: true,
                    x_expand: true,
                });
                // Date and weekday are separate labels inside a fixed-width
                // box. St's font-feature-settings does not give us tabular
                // figures, so "12-11" is 6px narrower than "12-06" and a
                // single label pushed the weekday left on those rows.
                const dayText = formatDayLabel(d.date, idx, lang);
                const dayParts = dayText.split(' ');
                const dayBox = new St.BoxLayout({
                    style_class: idx === 0 ? 'sw-daily-day sw-daily-today' : 'sw-daily-day',
                    y_align: Clutter.ActorAlign.CENTER,
                });
                const dateLbl = new St.Label({
                    style_class: 'sw-daily-date',
                    text: dayParts[0] ?? '',
                    y_align: Clutter.ActorAlign.CENTER,
                });
                const weekdayLbl = new St.Label({
                    style_class: 'sw-daily-weekday',
                    text: dayParts[1] ?? '',
                    y_align: Clutter.ActorAlign.CENTER,
                });
                dateLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
                weekdayLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
                dayBox.add_child(dateLbl);
                dayBox.add_child(weekdayLbl);

                const dailyIcon = new St.Icon({
                    style_class: 'sw-daily-icon',
                    icon_name: dIcon,
                    icon_size: Math.round(27 * this._uiScale),
                    y_align: Clutter.ActorAlign.CENTER,
                });
                this._applyWeatherIcon(dailyIcon, dIcon);

                const probLbl = new St.Label({
                    style_class: 'sw-daily-prob',
                    text: d.precip_prob_percent >= 15 ? `${d.precip_prob_percent}%` : '',
                    y_align: Clutter.ActorAlign.CENTER,
                });
                probLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;

                const condLbl = new St.Label({
                    style_class: 'sw-daily-cond',
                    text: translateCondition(d.condition_text, null, dIcon, lang),
                    x_expand: true,
                    y_align: Clutter.ActorAlign.CENTER,
                });

                const minLbl = new St.Label({
                    style_class: 'sw-daily-min',
                    text: formatTemp(d.temp_min_c, tUnit),
                    y_align: Clutter.ActorAlign.CENTER,
                });

                const barSpec = computeTempRangeBar({
                    dayMinC: d.temp_min_c,
                    dayMaxC: d.temp_max_c,
                    weekMinC: weekMin,
                    weekMaxC: weekMax,
                    trackWidth,
                    dotSize: Math.round(11 * this._uiScale),
                    currentTempC: cur.temp_c,
                    isToday: idx === 0,
                });

                const trackWrap = new St.Widget({
                    style_class: 'sw-temp-track-wrap',
                    layout_manager: new Clutter.BinLayout(),
                    y_align: Clutter.ActorAlign.CENTER,
                });
                const track = new St.Bin({
                    style_class: 'sw-temp-track',
                    y_align: Clutter.ActorAlign.CENTER,
                    x_align: Clutter.ActorAlign.START,
                });
                const fill = new St.Widget({
                    style_class: 'sw-temp-fill',
                });
                fill.set_style(
                    `margin-left: ${barSpec.leftPx}px; width: ${barSpec.barWidthPx}px; ` +
                    'background-gradient-direction: horizontal; ' +
                    `background-gradient-start: ${barSpec.startColor}; ` +
                    `background-gradient-end: ${barSpec.endColor};`
                );
                track.set_child(fill);
                trackWrap.add_child(track);

                if (barSpec.dotLeftPx !== null) {
                    const nowDot = new St.Widget({
                        style_class: 'sw-temp-now-dot',
                        x_align: Clutter.ActorAlign.START,
                        y_align: Clutter.ActorAlign.CENTER,
                    });
                    // margin-left, NOT translation_x: Clutter.BinLayout
                    // centres its children, so a translation on top of that
                    // centring doubled the offset and pushed the dot past the
                    // right edge of the track (it landed on the max temp).
                    nowDot.set_style(`margin-left: ${barSpec.dotLeftPx}px;`);
                    trackWrap.add_child(nowDot);
                }

                const maxLbl = new St.Label({
                    style_class: 'sw-daily-max',
                    text: formatTemp(d.temp_max_c, tUnit),
                    y_align: Clutter.ActorAlign.CENTER,
                });

                condLbl.clutter_text.ellipsize = Pango.EllipsizeMode.END;
                minLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
                maxLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;

                row.add_child(dayBox);
                row.add_child(dailyIcon);
                row.add_child(probLbl);
                row.add_child(condLbl);
                row.add_child(minLbl);
                row.add_child(trackWrap);
                row.add_child(maxLbl);
                this._dailyBox.add_child(row);
            });
        }

        // Strict 2x2 cross-grid balancing: always reset y_expand & y_align first so
        // toggling modules in live Prefs never leaves stale expansion flags behind.
        const twoCols = !plan.isNarrow && plan.left.length > 0 && plan.right.length > 0;

        this._heroCard.y_expand = false;
        this._heroCard.y_align = Clutter.ActorAlign.START;
        this._hourlySection.y_expand = false;
        this._hourlySection.y_align = Clutter.ActorAlign.START;
        this._hourlyBody.y_expand = false;
        this._metricsFrame.y_expand = false;
        this._metricsFrame.y_align = Clutter.ActorAlign.START;
        this._metricsGrid.y_expand = false;
        for (const cell of this._metricsGrid.get_children())
            cell.y_expand = false;
        this._dailySection.y_expand = false;
        this._dailySection.y_align = Clutter.ActorAlign.START;
        this._dailyBox.y_expand = false;
        for (const row of this._dailyBox.get_children())
            row.y_expand = false;

        const cardMap = {
            hero: this._heroCard,
            metrics: this._metricsFrame,
            hourly: this._hourlySection,
            daily: this._dailySection,
        };
        if (twoCols) {
            for (const p of plan.placements) {
                const actor = cardMap[p.key];
                actor.y_expand = true;
                actor.y_align = Clutter.ActorAlign.FILL;
                if (p.key === 'metrics') {
                    this._metricsGrid.y_expand = true;
                    this._metricsGrid.y_align = Clutter.ActorAlign.CENTER;
                } else if (p.key === 'daily') {
                    this._dailyBox.y_expand = true;
                    for (const row of this._dailyBox.get_children())
                        row.y_expand = true;
                } else if (p.key === 'hourly') {
                    this._hourlyBody.y_expand = true;
                }
            }
        }

        const layoutKey = plan.placements
            .map(p => `${p.key}:${p.col},${p.row},${p.colSpan},${p.rowSpan}`)
            .join('|');
        if (layoutKey !== this._lastLayoutKey) {
            // Cancel any in-flight enter stagger before detaching cards so no actor
            // is ever stranded unmapped at opacity = 0.
            this._resetEnterMotion();
            this._lastLayoutKey = layoutKey;
            const bodyLayout = this._bodyCols.layout_manager;
            for (const card of Object.values(cardMap))
                card.get_parent()?.remove_child(card);
            for (const p of plan.placements)
                bodyLayout.attach(cardMap[p.key], p.col, p.row, p.colSpan, p.rowSpan);
        }

        this._bodyCols.visible = plan.placements.length > 0;
        if (plan.isNarrow)
            this._root.add_style_class_name('sw-popover-narrow');
        else
            this._root.remove_style_class_name('sw-popover-narrow');

        this._renderSavedLocations(snap, lang, str, plan.isNarrow);
        this._renderOfficialWarnings(snap, lang);
        this._runDataMotion();
    }

    _renderOfficialWarnings(snap, lang) {
        if (!this._warningBanner)
            return;
        const banner = formatOfficialWarningBanner(snap?.official_warnings, lang);
        if (!banner) {
            this._warningBanner.visible = false;
            this._lastWarningSig = '';
            this._warningExpanded = false;
            return;
        }
        if (banner.sig !== this._lastWarningSig) {
            this._lastWarningSig = banner.sig;
            this._warningExpanded = false;
        }
        this._warningBanner.style_class = `sw-warning-banner sw-warning-${banner.color}`;
        this._warningIcon.icon_name = (banner.color === 'red' || banner.color === 'orange')
            ? 'weather-storm-symbolic'
            : 'dialog-warning-symbolic';
        this._warningBadge.text = banner.badge;
        this._warningHeadline.text = banner.headline;
        if (banner.extraCount > 0) {
            this._warningExtra.text = `+${banner.extraCount}`;
            this._warningExtra.visible = true;
        } else {
            this._warningExtra.visible = false;
        }
        this._warningMeta.text = banner.meta;
        this._warningMeta.visible = banner.meta.length > 0;
        this._warningDetail.text = banner.detail;
        this._warningDetail.visible = banner.detail.length > 0;

        const hasDetails = this._warningMeta.visible || this._warningDetail.visible;
        this._warningChevron.visible = hasDetails;
        this._warningChevron.icon_name = this._warningExpanded
            ? 'pan-up-symbolic'
            : 'pan-down-symbolic';
        this._warningDetailBox.visible = hasDetails && this._warningExpanded;
        this._warningBanner.accessible_name = `${banner.badge}: ${banner.headline}`;
        this._warningBanner.visible = true;
    }

    _renderSavedLocations(snap, lang, str, isNarrow = false) {
        if (!this._locStrip)
            return;
        this._locStrip.destroy_all_children();
        const locs = Array.isArray(snap.saved_locations) ? snap.saved_locations : [];
        if (locs.length < 2) {
            this._locStrip.visible = false;
            return;
        }
        const activeIdx = Number.isInteger(snap.active_location_index)
            ? snap.active_location_index
            : -1;
        const maxChips = isNarrow ? 5 : 8;
        const visibleCount = Math.min(locs.length, maxChips);
        for (let idx = 0; idx < visibleCount; idx++) {
            const loc = locs[idx];
            const isActive = idx === activeIdx;
            const name = formatCityName(loc, lang) || loc?.city || '';
            const lbl = new St.Label({
                style_class: 'sw-loc-chip-label',
                text: name,
                y_align: Clutter.ActorAlign.CENTER,
            });
            lbl.clutter_text.y_align = Clutter.ActorAlign.CENTER;
            lbl.clutter_text.ellipsize = Pango.EllipsizeMode.END;

            const chip = new St.Button({
                style_class: isActive ? 'sw-loc-chip sw-loc-chip-active' : 'sw-loc-chip',
                can_focus: true,
                reactive: !isActive,
                accessible_name: `${str.a11ySwitchCity}: ${name}`,
                y_align: Clutter.ActorAlign.CENTER,
                child: lbl,
            });
            if (!isActive) {
                const targetIdx = idx;
                chip.connect('clicked', () => {
                    if (this._onSelectLocation)
                        this._onSelectLocation(targetIdx);
                });
            }
            this._locStrip.add_child(chip);
        }
        this._locStrip.visible = true;
    }
});

const ALERT_DBUS_NAME = 'io.github.simpleweatherrs.Extension';
const ALERT_DBUS_PATH = '/io/github/simpleweatherrs/Extension';
const ALERT_DBUS_XML = `
<node>
  <interface name="io.github.simpleweatherrs.Extension">
    <method name="Notify">
      <arg type="s" direction="in" name="appName"/>
      <arg type="s" direction="in" name="title"/>
      <arg type="s" direction="in" name="body"/>
      <arg type="s" direction="in" name="icon"/>
      <arg type="b" direction="in" name="critical"/>
    </method>
    <method name="OpenPopover"/>
  </interface>
</node>`;

export default class SimpleWeatherRsExtension extends Extension {
    enable() {
        this._fetching = false;
        this._activeProc = null;
        this._loadSeq = 0;
        this._debounceId = 0;
        this._openIdleId = 0;
        this._lastCacheEtag = null;
        this._lastSnap = null;
        this._dbusImpl = null;
        this._dbusNameId = 0;
        this._notifySource = null;
        this._cancellable = new Gio.Cancellable();
        this._settings = this.getSettings();
        this._ifaceSettings = new Gio.Settings({schema_id: 'org.gnome.desktop.interface'});
        this._uiScaleChangedId = this._ifaceSettings.connect('changed', (_s, key) => {
            if (key === 'text-scaling-factor' || key === 'font-name')
                this._applyUiScale();
        });

        this._mountIndicator();

        this._settingsChangedId = this._settings.connect('changed', (_s, key) => {
            if (key === 'panel-position') {
                this._mountIndicator();
                this._loadCache(false);
            } else {
                this._indicator?.rerender();
            }
        });

        this._setupFileMonitor();
        this._exportNotificationService();
        this._loadCache(true);
    }

    _mountIndicator() {
        if (this._indicatorMenuId && this._indicator?.menu) {
            this._indicator.menu.disconnect(this._indicatorMenuId);
            this._indicatorMenuId = 0;
        }
        if (this._indicator) {
            this._indicator._unwatchMotionPreference();
            this._indicator._resetEnterMotion();
            this._indicator.setHeroAnimation(false);
            this._indicator.destroy();
            this._indicator = null;
        }

        const box = this._settings.get_string('panel-position');
        const validBox = ['left', 'center', 'right'].includes(box) ? box : 'center';
        const pos = validBox === 'center' ? 1 : 0;

        this._indicator = new WeatherPanelButton(
            this._settings,
            this.path,
            () => this.openPreferences(),
            () => this._triggerAutoLocate(),
            () => this._triggerFetch(true),
            idx => this._triggerSelectLocation(idx)
        );
        Main.panel.addToStatusArea('simple-weather-rs', this._indicator, pos, validBox);

        this._indicator._watchMotionPreference();

        this._indicatorMenuId = this._indicator.menu.connect('open-state-changed', (_m, isOpen) => {
            this._indicator?.setHeroAnimation(isOpen);
            if (isOpen) {
                this._loadCache(true);
                this._indicator?._runEnterMotion();
            } else {
                this._indicator?._resetEnterMotion();
            }
        });

        this._applyUiScale();
    }

    _applyUiScale() {
        if (!this._indicator || !this._ifaceSettings)
            return;
        const textScale = this._ifaceSettings.get_double('text-scaling-factor') || 1.0;
        const fontName = this._ifaceSettings.get_string('font-name') || '';
        const match = fontName.match(/(\d+(?:\.\d+)?)\s*$/);
        // GSettings font-name carries a POINT size; St renders px. At 96 dpi
        // 12pt == 16px, which is what GNOME itself uses for "Adwaita Sans 12".
        // The old code fed the point value straight into a px font-size, so
        // the whole popover rendered at 75% of the system font.
        const fontPt = match ? parseFloat(match[1]) : 12;
        const fontPx = fontPt * 96 / 72;
        const scale = Math.min(UI_SCALE_MAX, Math.max(UI_SCALE_MIN, textScale * fontPx / 16));
        this._indicator.setUiScale(16 * scale);
    }

    disable() {
        if (this._settingsChangedId && this._settings) {
            this._settings.disconnect(this._settingsChangedId);
            this._settingsChangedId = 0;
        }
        if (this._uiScaleChangedId && this._ifaceSettings) {
            this._ifaceSettings.disconnect(this._uiScaleChangedId);
            this._uiScaleChangedId = 0;
        }
        this._ifaceSettings = null;
        if (this._indicatorMenuId && this._indicator?.menu) {
            this._indicator.menu.disconnect(this._indicatorMenuId);
            this._indicatorMenuId = 0;
        }

        if (this._debounceId) {
            GLib.source_remove(this._debounceId);
            this._debounceId = 0;
        }
        if (this._openIdleId) {
            GLib.source_remove(this._openIdleId);
            this._openIdleId = 0;
        }

        if (this._monitorChangedId && this._monitor) {
            this._monitor.disconnect(this._monitorChangedId);
            this._monitorChangedId = 0;
        }
        if (this._monitor) {
            this._monitor.cancel();
            this._monitor = null;
        }

        if (this._cancellable) {
            this._cancellable.cancel();
            this._cancellable = null;
        }
        if (this._activeProc) {
            try {
                this._activeProc.force_exit();
            } catch (_e) {
                // process may already have exited
            }
            this._activeProc = null;
        }
        this._fetching = false;
        this._loadSeq++;
        this._lastSnap = null;
        this._lastCacheEtag = null;

        if (this._indicator) {
            this._indicator._unwatchMotionPreference();
            this._indicator._resetEnterMotion();
            this._indicator.setHeroAnimation(false);
            this._indicator.destroy();
            this._indicator = null;
        }
        this._unexportNotificationService();
        this._settings = null;
    }

    _openPopover() {
        if (Main.sessionMode?.isLocked)
            return;
        if (Main.overview?.visible)
            Main.overview.hide();
        Main.panel.statusArea?.dateMenu?.menu?.close?.();
        if (this._openIdleId)
            GLib.source_remove(this._openIdleId);
        // Defer one idle tick so MessageTray/dateMenu grab release finishes before
        // opening the weather popover, preventing immediate auto-dismissal.
        this._openIdleId = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._openIdleId = 0;
            if (!Main.sessionMode?.isLocked && this._indicator?.menu && !this._indicator.menu.isOpen)
                this._indicator.menu.open(true);
            return GLib.SOURCE_REMOVE;
        });
    }

    _showNativeNotification(appName, title, body, iconName, critical) {
        const lang = this._activeLang();
        const str = getUiStrings(lang);
        if (!this._notifySource) {
            this._notifySource = new MessageTray.Source({
                title: appName || str.appName,
                icon: Gio.ThemedIcon.new('weather-few-clouds-symbolic'),
            });
            this._notifySource.connect('destroy', () => {
                this._notifySource = null;
            });
            Main.messageTray.add(this._notifySource);
        }

        const icon = Gio.ThemedIcon.new(iconName || 'weather-few-clouds-symbolic');
        const notification = new MessageTray.Notification({
            source: this._notifySource,
            title: title || str.appName,
            body: body || '',
            gicon: icon,
            urgency: critical ? MessageTray.Urgency.CRITICAL : MessageTray.Urgency.NORMAL,
        });
        notification.connect('activated', () => this._openPopover());
        notification.addAction(lang === 'en' ? 'View Weather' : '查看天气', () => this._openPopover());

        if (typeof this._notifySource.addNotification === 'function')
            this._notifySource.addNotification(notification);
        else
            this._notifySource.showNotification?.(notification);
    }

    _exportNotificationService() {
        try {
            const handler = {
                Notify: (appName, title, body, icon, critical) => {
                    this._showNativeNotification(appName, title, body, icon, Boolean(critical));
                },
                OpenPopover: () => this._openPopover(),
            };
            this._dbusImpl = Gio.DBusExportedObject.wrapJSObject(ALERT_DBUS_XML, handler);
            this._dbusImpl.export(Gio.DBus.session, ALERT_DBUS_PATH);
            this._dbusNameId = Gio.bus_own_name(
                Gio.BusType.SESSION,
                ALERT_DBUS_NAME,
                Gio.BusNameOwnerFlags.NONE,
                null,
                null,
                null
            );
        } catch (e) {
            logError(e, 'SimpleWeatherRs dbus export');
        }
    }

    _unexportNotificationService() {
        if (this._dbusNameId) {
            Gio.bus_unown_name(this._dbusNameId);
            this._dbusNameId = 0;
        }
        if (this._dbusImpl) {
            this._dbusImpl.unexport();
            this._dbusImpl = null;
        }
        if (this._notifySource) {
            this._notifySource.destroy();
            this._notifySource = null;
        }
    }

    _setupFileMonitor() {
        const cacheFile = Gio.File.new_for_path(getCachePath());
        const cacheDir = cacheFile.get_parent();
        try {
            cacheDir.make_directory_with_parents(null);
        } catch (e) {
            if (!e.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.EXISTS))
                logError(e, 'SimpleWeatherRs mkdir');
        }

        try {
            // Monitor cache directory with WATCH_MOVES so atomic rename(tmp -> weather.json) never loses inotify
            this._monitor = cacheDir.monitor_directory(Gio.FileMonitorFlags.WATCH_MOVES, null);
            this._monitorChangedId = this._monitor.connect('changed', (_mon, file, otherFile, eventType) => {
                const name = file?.get_basename();
                const otherName = otherFile?.get_basename();
                if (name !== 'weather.json' && otherName !== 'weather.json')
                    return;
                if (
                    eventType === Gio.FileMonitorEvent.CHANGES_DONE_HINT ||
                    eventType === Gio.FileMonitorEvent.CREATED ||
                    eventType === Gio.FileMonitorEvent.CHANGED ||
                    eventType === Gio.FileMonitorEvent.MOVED_IN ||
                    eventType === Gio.FileMonitorEvent.RENAMED
                ) {
                    if (this._debounceId)
                        GLib.source_remove(this._debounceId);
                    this._debounceId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 80, () => {
                        this._debounceId = 0;
                        this._loadCache(false);
                        return GLib.SOURCE_REMOVE;
                    });
                }
            });
        } catch (e) {
            logError(e, 'SimpleWeatherRs monitor');
        }
    }

    _loadCache(fetchIfStale = true) {
        const path = getCachePath();
        const file = Gio.File.new_for_path(path);
        const cancellable = this._cancellable;
        const seq = ++this._loadSeq;

        file.load_contents_async(cancellable, (src, res) => {
            if (!cancellable || cancellable.is_cancelled() || seq !== this._loadSeq)
                return;
            try {
                const [ok, bytes, etag] = src.load_contents_finish(res);
                if (!ok)
                    return;

                // Fast path: unchanged file etag + already rendered -> zero JSON parse, zero rebuild
                if (etag && etag === this._lastCacheEtag && this._lastSnap && this._indicator?.hasRendered()) {
                    this._indicator._updateObsLine(this._lastSnap);
                    if (fetchIfStale) {
                        const nowSecs = Math.floor(Date.now() / 1000);
                        const age = nowSecs - (this._lastSnap.fetched_at_unix ?? 0);
                        if (age < 0 || age > STALE_SECONDS)
                            this._triggerFetch(false);
                    }
                    return;
                }

                const jsonText = new TextDecoder().decode(bytes);
                const snap = JSON.parse(jsonText);
                if (!snap || typeof snap !== 'object' || !snap.current)
                    return;
                this._lastCacheEtag = etag ?? null;
                this._lastSnap = snap;

                // The backend bumps schema_version when field meaning changes.
                // Unknown future versions still render (every optional field has a
                // fallback), but they must be visible in the log rather than being
                // read silently wrong.
                if (Number.isFinite(snap.schema_version) && snap.schema_version > SUPPORTED_SCHEMA_VERSION)
                    log(`SimpleWeatherRs: cache schema ${snap.schema_version} is newer than supported ${SUPPORTED_SCHEMA_VERSION}; some fields may be misread`);

                this._indicator?.updateFromSnapshot(snap);

                if (fetchIfStale) {
                    const nowSecs = Math.floor(Date.now() / 1000);
                    const age = nowSecs - (snap.fetched_at_unix ?? 0);
                    if (age < 0 || age > STALE_SECONDS)
                        this._triggerFetch(false);
                }
            } catch (e) {
                if (e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    return;
                if (e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND)) {
                    if (fetchIfStale)
                        this._triggerFetch(false);
                    return;
                }
                logError(e, 'SimpleWeatherRs read cache');
            }
        });
    }

    _activeLang() {
        const pref = this._settings?.get_string('ui-language') ?? 'auto';
        const hint = GLib.get_language_names?.().join(',') ?? '';
        return resolveLanguage(pref, hint);
    }

    _triggerFetch(force = false) {
        const args = force
            ? ['fetch', '--force']
            : ['fetch', '--max-age-secs', String(STALE_SECONDS)];
        this._runWeatherctlAction(args, getUiStrings(this._activeLang()).refreshing);
    }

    _triggerAutoLocate() {
        const lang = this._activeLang();
        this._runWeatherctlAction(
            ['auto-locate', '--apply', '--fetch', '--lang', lang],
            getUiStrings(lang).locating
        );
    }

    _triggerSelectLocation(idx) {
        if (!Number.isInteger(idx) || idx < 0)
            return;
        const lang = this._activeLang();
        this._runWeatherctlAction(
            ['locations', 'select', String(idx), '--fetch'],
            getUiStrings(lang).switching
        );
    }

    _runWeatherctlAction(args, statusText) {
        if (this._fetching)
            return;
        const cancellable = this._cancellable;
        if (!cancellable || cancellable.is_cancelled())
            return;
        const bin = resolveWeatherctlPath();
        if (!bin) {
            const str = getUiStrings(this._activeLang());
            this._indicator?.setRefreshing(false, str.refreshing, str.missingBinSuffix);
            // Full setup guidance goes in the tooltip: the status line is
            // one line wide, but an EGO / fresh-clone user has no other hint
            // that the Rust backend is a separate install step.
            if (this._indicator?._obsLabel)
                this._indicator._obsLabel.clutter_text.set_tooltip_text(str.missingBinHelp);
            return;
        }

        this._fetching = true;
        this._indicator?.setRefreshing(true, statusText);
        try {
            const proc = Gio.Subprocess.new([bin, ...args], Gio.SubprocessFlags.NONE);
            this._activeProc = proc;
            proc.wait_async(cancellable, (source, res) => {
                if (cancellable.is_cancelled())
                    return;
                if (this._activeProc === proc)
                    this._activeProc = null;
                this._fetching = false;
                let failed = false;
                try {
                    source.wait_finish(res);
                    failed = !source.get_successful();
                    if (!failed)
                        this._loadCache(false);
                } catch (e) {
                    if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED)) {
                        failed = true;
                        logError(e, 'SimpleWeatherRs weatherctl wait');
                    }
                } finally {
                    const str = getUiStrings(this._activeLang());
                    this._indicator?.setRefreshing(
                        false,
                        str.refreshing,
                        failed ? str.netErrSuffix : null
                    );
                }
            });
        } catch (e) {
            this._activeProc = null;
            this._fetching = false;
            const str = getUiStrings(this._activeLang());
            this._indicator?.setRefreshing(false, str.refreshing, str.launchErrSuffix);
            logError(e, 'SimpleWeatherRs spawn weatherctl');
        }
    }
}
