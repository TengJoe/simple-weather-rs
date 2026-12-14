/*
 * Copyright 2026 Joey Deng
 * Dynamic Libadwaita preferences UI for SimpleWeather RS.
 * Licensed under GNU GPL v3.0 or later.
 */
import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import {
    formatCityName,
    formatPillParts,
    formatSyncLabel,
    formatTemp,
    getUiStrings,
    resolveLanguage,
    translateCondition,
} from './lib/weatherHelpers.js';

const DEFAULT_WEATHERCTL_PATH = GLib.build_filenamev([
    GLib.get_home_dir(),
    '.local',
    'libexec',
    'simple-weather-rs',
    'weatherctl',
]);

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

const OM_MODELS = ['best_match', 'ecmwf_ifs025', 'gfs_seamless', 'icon_seamless'];
const LANG_KEYS = ['auto', 'zh', 'en'];

function getCachePath() {
    return GLib.build_filenamev([GLib.get_user_cache_dir(), 'simple-weather-rs', 'weather.json']);
}

function runWeatherctlAsync(argv, cancellable, onDone, opts = {}) {
    const {stdinText = null, activeProcs = null} = opts;
    try {
        const bin = resolveWeatherctlPath();
        if (!bin) {
            if (!cancellable?.is_cancelled())
                onDone(false, '', 'weatherctl executable not found');
            return;
        }
        let flags = Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_PIPE;
        if (stdinText !== null)
            flags |= Gio.SubprocessFlags.STDIN_PIPE;
        const proc = Gio.Subprocess.new([bin, ...argv], flags);
        activeProcs?.add(proc);
        proc.communicate_utf8_async(stdinText, cancellable, (source, res) => {
            activeProcs?.delete(proc);
            if (cancellable?.is_cancelled())
                return;
            try {
                const [, stdout, stderr] = source.communicate_utf8_finish(res);
                if (cancellable?.is_cancelled())
                    return;
                onDone(source.get_successful(), stdout ?? '', stderr ?? '');
            } catch (e) {
                if (cancellable?.is_cancelled() || e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    return;
                onDone(false, '', e.message);
            }
        });
    } catch (e) {
        if (!cancellable?.is_cancelled())
            onDone(false, '', e.message);
    }
}

function clearListBox(listBox) {
    let child = listBox.get_first_child();
    while (child) {
        const next = child.get_next_sibling();
        listBox.remove(child);
        child = next;
    }
}

function replaceStringList(comboRow, items) {
    const idx = comboRow.selected;
    const model = new Gtk.StringList();
    items.forEach(item => model.append(item));
    comboRow.model = model;
    comboRow.selected = Math.max(0, Math.min(items.length - 1, idx));
}

export default class SimpleWeatherRsPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();
        window.set_default_size(640, 760);
        const cancellable = new Gio.Cancellable();
        const activeProcs = new Set();
        let windowClosed = false;
        let syncingCombos = false;
        let mutatingConfig = false;

        const activeLang = () => resolveLanguage(
            settings.get_string('ui-language'),
            GLib.get_language_names().join(',')
        );
        const t = (zh, en) => (activeLang() === 'en' ? en : zh);

        const toast = msg => {
            if (!windowClosed)
                window.add_toast(new Adw.Toast({title: String(msg ?? ''), use_markup: false, timeout: 3}));
        };

        let latestSnap = null;
        let currentConfig = null;
        let cacheLoadSeq = 0;

        // ============================================================
        // Page 1: Location & Source / 位置与数据源
        // ============================================================
        const locPage = new Adw.PreferencesPage({
            icon_name: 'find-location-symbolic',
        });
        window.add(locPage);

        const statusGroup = new Adw.PreferencesGroup();
        const statusRow = new Adw.ActionRow({
            title: t('读取缓存中…', 'Loading cache…'),
            subtitle: '',
            use_markup: false,
        });
        const statusIcon = new Gtk.Image({
            icon_name: 'weather-few-clouds-symbolic',
            pixel_size: 28,
        });
        statusRow.add_prefix(statusIcon);

        const quickRefreshBtn = new Gtk.Button({
            icon_name: 'view-refresh-symbolic',
            valign: Gtk.Align.CENTER,
            css_classes: ['flat'],
        });
        statusRow.add_suffix(quickRefreshBtn);
        statusGroup.add(statusRow);
        locPage.add(statusGroup);

        // Saved Locations / Bookmarks group
        const savedGroup = new Adw.PreferencesGroup();
        const bookmarkCurContent = new Adw.ButtonContent({
            icon_name: 'bookmark-new-symbolic',
            label: t('收藏当前', 'Bookmark Current'),
        });
        const bookmarkCurBtn = new Gtk.Button({
            child: bookmarkCurContent,
            valign: Gtk.Align.CENTER,
            css_classes: ['flat'],
        });
        savedGroup.header_suffix = bookmarkCurBtn;

        const savedListBox = new Gtk.ListBox({
            selection_mode: Gtk.SelectionMode.NONE,
            css_classes: ['boxed-list'],
        });
        const savedListWrap = new Adw.PreferencesRow({
            activatable: false,
            selectable: false,
            child: savedListBox,
        });
        savedGroup.add(savedListWrap);
        locPage.add(savedGroup);

        // City search with auto-collapse
        const searchGroup = new Adw.PreferencesGroup();
        const autoLocateRow = new Adw.ActionRow();
        const autoLocateBtn = new Gtk.Button({
            valign: Gtk.Align.CENTER,
        });
        autoLocateRow.add_suffix(autoLocateBtn);
        searchGroup.add(autoLocateRow);

        const searchEntry = new Adw.EntryRow();
        const dismissBtn = new Gtk.Button({
            icon_name: 'window-close-symbolic',
            valign: Gtk.Align.CENTER,
            css_classes: ['flat'],
            visible: false,
        });
        const searchBtn = new Gtk.Button({
            valign: Gtk.Align.CENTER,
            css_classes: ['suggested-action'],
        });
        searchEntry.add_suffix(dismissBtn);
        searchEntry.add_suffix(searchBtn);
        searchGroup.add(searchEntry);

        const resultsBox = new Gtk.ListBox({
            selection_mode: Gtk.SelectionMode.NONE,
            css_classes: ['boxed-list'],
        });
        const resultsWrap = new Adw.PreferencesRow({
            activatable: false,
            selectable: false,
            child: resultsBox,
            visible: false,
        });
        searchGroup.add(resultsWrap);

        let lastSearchState = null;

        const hideSearchResults = (clearInput = false) => {
            lastSearchState = null;
            clearListBox(resultsBox);
            resultsWrap.visible = false;
            dismissBtn.visible = false;
            if (clearInput)
                searchEntry.text = '';
        };
        dismissBtn.connect('clicked', () => hideSearchResults(true));
        searchEntry.connect('notify::text', () => {
            if (searchEntry.text.trim() === '' && resultsWrap.visible)
                hideSearchResults(false);
        });

        // Collapsible manual coordinates expander
        const manualExpander = new Adw.ExpanderRow({expanded: false});
        const cityRow = new Adw.EntryRow();
        const latRow = new Adw.EntryRow();
        const lonRow = new Adw.EntryRow();
        const tzRow = new Adw.EntryRow();
        const saveLocRow = new Adw.ActionRow();
        const saveLocBtn = new Gtk.Button({
            valign: Gtk.Align.CENTER,
            css_classes: ['suggested-action'],
        });
        saveLocRow.add_suffix(saveLocBtn);

        manualExpander.add_row(cityRow);
        manualExpander.add_row(latRow);
        manualExpander.add_row(lonRow);
        manualExpander.add_row(tzRow);
        manualExpander.add_row(saveLocRow);
        searchGroup.add(manualExpander);
        locPage.add(searchGroup);

        // Provider config group
        const provGroup = new Adw.PreferencesGroup();
        const provRow = new Adw.ComboRow({
            model: Gtk.StringList.new(['Open-Meteo', '和风天气']),
        });

        const omModelRow = new Adw.ComboRow({
            model: Gtk.StringList.new(['Best Match', 'ECMWF', 'GFS', 'DWD ICON']),
        });

        const qwHostRow = new Adw.EntryRow({title: 'API Host'});
        const qwKeyRow = new Adw.PasswordEntryRow({title: 'API Key'});
        const qwLimitSpin = new Adw.SpinRow({
            adjustment: new Gtk.Adjustment({
                lower: 1000,
                upper: 50000,
                step_increment: 1000,
                value: 40000,
            }),
        });

        const refreshSpin = new Adw.SpinRow({
            adjustment: new Gtk.Adjustment({
                lower: 10,
                upper: 120,
                step_increment: 5,
                value: 15,
            }),
        });

        const saveProvRow = new Adw.ActionRow();
        const saveProvBtn = new Gtk.Button({
            valign: Gtk.Align.CENTER,
            css_classes: ['suggested-action'],
        });
        saveProvRow.add_suffix(saveProvBtn);

        provGroup.add(provRow);
        provGroup.add(omModelRow);
        provGroup.add(qwHostRow);
        provGroup.add(qwKeyRow);
        provGroup.add(qwLimitSpin);
        provGroup.add(refreshSpin);
        provGroup.add(saveProvRow);
        locPage.add(provGroup);

        // Zero-resident weather shift alerts group
        const alertsGroup = new Adw.PreferencesGroup();
        const alertsSwitch = new Adw.SwitchRow({active: true});
        const alertCooldownSpin = new Adw.SpinRow({
            adjustment: new Gtk.Adjustment({
                lower: 15,
                upper: 1440,
                step_increment: 30,
                value: 180,
            }),
        });
        const alertsActionRow = new Adw.ActionRow();
        const alertsTestBtn = new Gtk.Button({
            valign: Gtk.Align.CENTER,
            css_classes: ['flat'],
        });
        const alertsSaveBtn = new Gtk.Button({
            valign: Gtk.Align.CENTER,
            css_classes: ['suggested-action'],
        });
        alertsActionRow.add_suffix(alertsTestBtn);
        alertsActionRow.add_suffix(alertsSaveBtn);
        alertsGroup.add(alertsSwitch);
        alertsGroup.add(alertCooldownSpin);
        alertsGroup.add(alertsActionRow);
        locPage.add(alertsGroup);

        const syncProviderVisibility = () => {
            const isQw = provRow.selected === 1;
            omModelRow.visible = !isQw;
            qwHostRow.visible = isQw;
            qwKeyRow.visible = isQw;
            qwLimitSpin.visible = isQw;
        };
        provRow.connect('notify::selected', () => {
            if (!syncingCombos)
                syncProviderVisibility();
        });

        // ============================================================
        // Page 2: Panel & Display / 顶栏与显示
        // ============================================================
        const layoutPage = new Adw.PreferencesPage({
            icon_name: 'preferences-desktop-display-symbolic',
        });
        window.add(layoutPage);

        // Live top-bar pill preview
        const previewGroup = new Adw.PreferencesGroup();
        const previewBox = new Gtk.Box({
            orientation: Gtk.Orientation.HORIZONTAL,
            spacing: 8,
            halign: Gtk.Align.CENTER,
            margin_top: 10,
            margin_bottom: 10,
            margin_start: 16,
            margin_end: 16,
        });
        const previewClock = new Gtk.Label({css_classes: ['heading']});
        const previewPillBox = new Gtk.Box({
            orientation: Gtk.Orientation.HORIZONTAL,
            spacing: 6,
            margin_start: 10,
        });
        const previewCity = new Gtk.Label({
            label: '',
            css_classes: ['dim-label'],
            valign: Gtk.Align.CENTER,
            visible: false,
        });
        const previewIcon = new Gtk.Image({
            icon_name: 'weather-few-clouds-symbolic',
            pixel_size: 16,
            valign: Gtk.Align.CENTER,
        });
        const previewLbl = new Gtk.Label({
            label: '16°',
            css_classes: ['heading'],
            valign: Gtk.Align.CENTER,
        });
        const previewCond = new Gtk.Label({
            label: '',
            css_classes: ['dim-label'],
            valign: Gtk.Align.CENTER,
            visible: false,
        });
        previewPillBox.append(previewCity);
        previewPillBox.append(previewIcon);
        previewPillBox.append(previewLbl);
        previewPillBox.append(previewCond);
        previewBox.append(previewClock);
        previewBox.append(previewPillBox);

        const previewFrame = new Gtk.Frame({
            css_classes: ['card'],
            child: previewBox,
        });
        const previewRow = new Adw.PreferencesRow({
            activatable: false,
            selectable: false,
            child: previewFrame,
        });
        previewGroup.add(previewRow);
        layoutPage.add(previewGroup);

        const panelGroup = new Adw.PreferencesGroup();
        const posKeys = ['center', 'right', 'left'];
        const posRow = new Adw.ComboRow({
            model: Gtk.StringList.new(['Center', 'Right', 'Left']),
            selected: Math.max(0, posKeys.indexOf(settings.get_string('panel-position'))),
        });
        posRow.connect('notify::selected', () => {
            if (!syncingCombos)
                settings.set_string('panel-position', posKeys[posRow.selected] ?? 'center');
        });
        panelGroup.add(posRow);

        const addSwitch = (group, key) => {
            const row = new Adw.SwitchRow();
            settings.bind(key, row, 'active', Gio.SettingsBindFlags.DEFAULT);
            group.add(row);
            return row;
        };

        const swPanelIcon = addSwitch(panelGroup, 'show-panel-icon');
        const swPanelTemp = addSwitch(panelGroup, 'show-panel-temp');
        const swPanelCond = addSwitch(panelGroup, 'show-panel-condition');
        const swPanelCity = addSwitch(panelGroup, 'show-panel-city');
        layoutPage.add(panelGroup);

        const sectionGroup = new Adw.PreferencesGroup();
        const swHero = addSwitch(sectionGroup, 'show-hero-section');
        const swMetrics = addSwitch(sectionGroup, 'show-metrics-section');
        const swHourly = addSwitch(sectionGroup, 'show-hourly-section');

        const hourlySpin = new Adw.SpinRow({
            adjustment: new Gtk.Adjustment({lower: 4, upper: 8, step_increment: 1}),
        });
        settings.bind('hourly-count', hourlySpin, 'value', Gio.SettingsBindFlags.DEFAULT);
        settings.bind('show-hourly-section', hourlySpin, 'visible', Gio.SettingsBindFlags.GET);
        sectionGroup.add(hourlySpin);

        const swDaily = addSwitch(sectionGroup, 'show-daily-section');
        const dailySpin = new Adw.SpinRow({
            adjustment: new Gtk.Adjustment({lower: 3, upper: 7, step_increment: 1}),
        });
        settings.bind('daily-count', dailySpin, 'value', Gio.SettingsBindFlags.DEFAULT);
        settings.bind('show-daily-section', dailySpin, 'visible', Gio.SettingsBindFlags.GET);
        sectionGroup.add(dailySpin);
        layoutPage.add(sectionGroup);

        const unitGroup = new Adw.PreferencesGroup();
        const tempRow = new Adw.ComboRow({
            model: Gtk.StringList.new(['Celsius (°C)', 'Fahrenheit (°F)']),
            selected: settings.get_string('temp-unit') === 'f' ? 1 : 0,
        });
        tempRow.connect('notify::selected', () => {
            if (!syncingCombos)
                settings.set_string('temp-unit', tempRow.selected === 1 ? 'f' : 'c');
        });

        const windRow = new Adw.ComboRow({
            model: Gtk.StringList.new(['km/h', 'm/s']),
            selected: settings.get_string('wind-unit') === 'ms' ? 1 : 0,
        });
        windRow.connect('notify::selected', () => {
            if (!syncingCombos)
                settings.set_string('wind-unit', windRow.selected === 1 ? 'ms' : 'kmh');
        });

        const langRow = new Adw.ComboRow({
            model: Gtk.StringList.new(['Auto (System)', '简体中文', 'English']),
            selected: Math.max(0, LANG_KEYS.indexOf(settings.get_string('ui-language'))),
        });
        langRow.connect('notify::selected', () => {
            if (!syncingCombos)
                settings.set_string('ui-language', LANG_KEYS[langRow.selected] ?? 'auto');
        });

        unitGroup.add(tempRow);
        unitGroup.add(windRow);
        unitGroup.add(langRow);
        layoutPage.add(unitGroup);

        // ============================================================
        // Dynamic synchronization helpers
        // ============================================================
        const updateLivePreview = () => {
            const lang = activeLang();
            const str = getUiStrings(lang);
            const cur = latestSnap?.current;
            const city = latestSnap
                ? formatCityName(latestSnap, lang)
                : (cityRow.text ? formatCityName(cityRow.text, lang) : str.defaultCity);
            const tempC = cur?.temp_c ?? 16;
            const cond = translateCondition(
                cur?.condition_text,
                cur?.weather_code,
                cur?.icon_name,
                lang
            );
            const pillState = formatPillParts({
                city,
                tempC,
                conditionText: cond,
                tempUnit: settings.get_string('temp-unit'),
                showIcon: settings.get_boolean('show-panel-icon'),
                showTemp: settings.get_boolean('show-panel-temp'),
                showCond: settings.get_boolean('show-panel-condition'),
                showCity: settings.get_boolean('show-panel-city'),
            });

            previewClock.label = str.previewClockSample;
            previewCity.label = pillState.cityText;
            previewCity.visible = pillState.showCity;

            previewIcon.icon_name = cur?.icon_name || 'weather-few-clouds-symbolic';
            previewIcon.visible = pillState.showIcon;

            previewLbl.label = pillState.tempText;
            previewLbl.visible = pillState.showTemp;

            previewCond.label = pillState.condText;
            previewCond.visible = pillState.showCond;
        };

        const updateStatusHeader = () => {
            const lang = activeLang();
            const cur = latestSnap?.current;
            if (!latestSnap || !cur)
                return;
            statusIcon.icon_name = cur.icon_name || 'weather-few-clouds-symbolic';
            const syncInfo = formatSyncLabel({
                providerLabel: latestSnap.provider_label,
                observedAt: latestSnap.observed_at,
                fetchedAtUnix: latestSnap.fetched_at_unix,
                includeSeconds: true,
                lang,
            });
            const tempText = formatTemp(cur.temp_c, settings.get_string('temp-unit'));
            const condText = translateCondition(cur.condition_text, cur.weather_code, cur.icon_name, lang);
            statusRow.title = `${formatCityName(latestSnap, lang)} · ${tempText} ${condText}`;
            const coords = Number.isFinite(latestSnap.latitude) && Number.isFinite(latestSnap.longitude)
                ? ` · (${latestSnap.latitude.toFixed(2)}, ${latestSnap.longitude.toFixed(2)})`
                : '';
            statusRow.subtitle = `${syncInfo}${coords}`;
        };

        const syncCombosFromSettings = () => {
            syncingCombos = true;
            try {
                posRow.selected = Math.max(0, posKeys.indexOf(settings.get_string('panel-position')));
                tempRow.selected = settings.get_string('temp-unit') === 'f' ? 1 : 0;
                windRow.selected = settings.get_string('wind-unit') === 'ms' ? 1 : 0;
                langRow.selected = Math.max(0, LANG_KEYS.indexOf(settings.get_string('ui-language')));
            } finally {
                syncingCombos = false;
            }
        };

        const applyLanguage = () => {
            syncingCombos = true;
            try {
                window.title = t('简约天气 · 设置', 'SimpleWeather RS · Preferences');
                locPage.title = t('位置与数据源', 'Location & Source');
                statusGroup.title = t('当前状态', 'Current Status');
                if (!latestSnap?.current)
                    statusRow.title = t('读取缓存中…', 'Loading cache…');
                quickRefreshBtn.tooltip_text = t('立即刷新', 'Refresh now');

                savedGroup.title = t('收藏城市', 'Saved Locations');
                savedGroup.description = t(
                    '收藏 2 个及以上城市时，顶栏弹出面板自动显示一键切换条（最多 12 个）',
                    'Save 2 or more cities to show a one-click switcher in the top-bar popover (up to 12)'
                );
                bookmarkCurContent.label = t('收藏当前', 'Bookmark Current');

                searchGroup.title = t('城市与位置', 'City & Location');
                autoLocateRow.title = t('自动定位', 'Auto Locate');
                autoLocateRow.subtitle = t('按当前网络位置单次校准', 'Calibrate once from your current IP location');
                autoLocateBtn.label = t('定位', 'Locate');
                searchEntry.title = t('搜索城市、区县或街道', 'Search city, district, or street');
                dismissBtn.tooltip_text = t('清除结果', 'Clear results');
                searchBtn.label = t('搜索', 'Search');

                manualExpander.title = t('自定义坐标', 'Custom Coordinates');
                manualExpander.subtitle = t('手动设置城市名称、经纬度与时区', 'Set city name, coordinates, and timezone manually');
                cityRow.title = t('城市名称', 'City name');
                latRow.title = t('纬度', 'Latitude');
                lonRow.title = t('经度', 'Longitude');
                tzRow.title = t('时区', 'Timezone');
                saveLocRow.title = t('应用自定义坐标', 'Apply custom coordinates');
                saveLocBtn.label = t('保存', 'Save');

                provGroup.title = t('气象数据源', 'Weather Provider');
                provRow.title = t('服务提供商', 'Provider');
                replaceStringList(provRow, ['Open-Meteo', t('和风天气', 'QWeather')]);
                omModelRow.title = t('预报模型', 'Forecast model');
                replaceStringList(omModelRow, [
                    t('自动匹配 (Best Match)', 'Best Match (Auto)'),
                    'ECMWF',
                    'GFS',
                    'DWD ICON',
                ]);
                qwLimitSpin.title = t('月度调用熔断上限（防计费）', 'Monthly quota guard (requests)');
                qwLimitSpin.subtitle = t(
                    '达上限后自动切回免费 Open-Meteo · NMC，次月 1 日恢复（免费额度 50,000）',
                    'Auto-falls back to free Open-Meteo when reached; resets on the 1st'
                );
                refreshSpin.title = t('自动刷新间隔（分钟）', 'Refresh interval (minutes)');
                saveProvRow.title = t('数据源配置', 'Provider configuration');
                saveProvBtn.label = t('应用', 'Apply');

                alertsGroup.title = t('变天桌面提醒', 'Weather Shift Alerts');
                alertsGroup.description = t(
                    '仅在刷新天气时评估，零常驻后台进程；命中地方官方预警、剧烈天气、临近降雨、强阵风、重度污染或骤降温时发桌面通知',
                    'Evaluated on fetch with zero resident daemon — notifies on official warnings, severe weather, incoming rain, strong gusts, poor AQI, or sharp temp drops'
                );
                alertsSwitch.title = t('启用桌面提醒', 'Enable desktop alerts');
                alertCooldownSpin.title = t('同类提醒冷却时间（分钟）', 'Cooldown per alert type (minutes)');
                alertsActionRow.title = t('提醒设置', 'Alert preferences');
                alertsTestBtn.label = t('测试通知', 'Test');
                alertsSaveBtn.label = t('应用', 'Apply');

                layoutPage.title = t('顶栏与显示', 'Panel & Display');
                previewGroup.title = t('顶栏预览', 'Top Bar Preview');
                panelGroup.title = t('顶栏布局', 'Top Bar Layout');
                posRow.title = t('显示位置', 'Position');
                replaceStringList(posRow, [t('居中', 'Center'), t('右侧', 'Right'), t('左侧', 'Left')]);

                swPanelIcon.title = t('天气图标', 'Weather icon');
                swPanelTemp.title = t('当前温度', 'Temperature');
                swPanelCond.title = t('天气状况', 'Condition text');
                swPanelCity.title = t('城市名称', 'City name');

                sectionGroup.title = t('面板内容', 'Popover Sections');
                swHero.title = t('实况概览', 'Hero Overview');
                swMetrics.title = t('实况指标', 'Live Metrics');
                swMetrics.subtitle = t(
                    '湿度、风力、紫外线、PM2.5、气压与能见度等趋势条',
                    'Humidity, wind, UV, PM2.5, pressure, visibility & conditional gust bars'
                );
                swHourly.title = t('逐小时趋势', 'Hourly Trend');
                hourlySpin.title = t('显示时段数', 'Hourly slots');
                swDaily.title = t('未来预报', 'Forecast');
                dailySpin.title = t('预报天数', 'Forecast days');

                unitGroup.title = t('单位与语言', 'Units & Language');
                tempRow.title = t('温度单位', 'Temperature unit');
                replaceStringList(tempRow, [t('摄氏度 (°C)', 'Celsius (°C)'), t('华氏度 (°F)', 'Fahrenheit (°F)')]);
                windRow.title = t('风速单位', 'Wind unit');
                langRow.title = t('界面语言', 'Display language');
                replaceStringList(langRow, [t('跟随系统 (Auto)', 'Auto (System)'), '简体中文', 'English']);
            } finally {
                syncingCombos = false;
            }
            updateStatusHeader();
            updateLivePreview();
            renderSavedLocations();
            if (lastSearchState && resultsWrap.visible)
                renderSearchResults();
        };

        const runBookmarkAction = (args, successMsg) => {
            if (mutatingConfig)
                return;
            setConfigBusy(true);
            runWeatherctlAsync(args, cancellable, (ok, stdout, stderr) => {
                if (windowClosed)
                    return;
                setConfigBusy(false);
                if (ok) {
                    loadConfigIntoUI(true);
                    toast(successMsg);
                } else {
                    toast(`${t('操作失败', 'Action failed')}: ${stderr.trim() || stdout.trim()}`);
                }
            }, {activeProcs});
        };

        const renderSavedLocations = () => {
            clearListBox(savedListBox);
            const locs = Array.isArray(currentConfig?.saved_locations)
                ? currentConfig.saved_locations
                : [];
            if (locs.length === 0) {
                const emptyRow = new Adw.ActionRow({
                    title: t('尚未收藏任何城市', 'No saved locations yet'),
                    subtitle: t(
                        '点击右上角「收藏当前」，或在下方搜索结果中点击书签图标添加',
                        'Click "Bookmark Current" above or the bookmark icon on any search result'
                    ),
                    use_markup: false,
                });
                savedListBox.append(emptyRow);
                return;
            }
            const lang = activeLang();
            const curLat = Number(currentConfig?.latitude);
            const curLon = Number(currentConfig?.longitude);
            let activeIdx = locs.findIndex(l =>
                Math.abs(Number(l.latitude) - curLat) <= 1e-2 &&
                Math.abs(Number(l.longitude) - curLon) <= 1e-2 &&
                l.city === currentConfig?.city
            );
            if (activeIdx < 0) {
                activeIdx = locs.findIndex(l =>
                    Math.abs(Number(l.latitude) - curLat) <= 1e-2 &&
                    Math.abs(Number(l.longitude) - curLon) <= 1e-2
                );
            }

            locs.forEach((loc, idx) => {
                const isActive = idx === activeIdx;
                const displayName = formatCityName(loc, lang) || loc.city || '';
                const coordsText = `${Number(loc.latitude ?? 0).toFixed(2)}, ${Number(loc.longitude ?? 0).toFixed(2)} · ${loc.timezone || 'auto'}`;
                const row = new Adw.ActionRow({
                    title: String(displayName),
                    subtitle: isActive ? `${t('当前城市', 'Active')} · ${coordsText}` : coordsText,
                    use_markup: false,
                });
                if (!isActive) {
                    const switchBtn = new Gtk.Button({
                        label: t('切换', 'Switch'),
                        valign: Gtk.Align.CENTER,
                        css_classes: ['flat'],
                    });
                    switchBtn.connect('clicked', () => {
                        runBookmarkAction(
                            ['locations', 'select', String(idx), '--fetch'],
                            t(`已切换至 ${displayName}`, `Switched to ${displayName}`)
                        );
                    });
                    row.add_suffix(switchBtn);
                }
                const delBtn = new Gtk.Button({
                    icon_name: 'user-trash-symbolic',
                    valign: Gtk.Align.CENTER,
                    css_classes: ['flat'],
                    tooltip_text: t('移除收藏', 'Remove bookmark'),
                });
                delBtn.connect('clicked', () => {
                    runBookmarkAction(
                        ['locations', 'remove', String(idx)],
                        t(`已移除 ${displayName}`, `Removed ${displayName}`)
                    );
                });
                row.add_suffix(delBtn);
                savedListBox.append(row);
            });
        };

        applyLanguage();

        const loadCachePreview = () => {
            if (windowClosed)
                return;
            const file = Gio.File.new_for_path(getCachePath());
            const seq = ++cacheLoadSeq;
            file.load_contents_async(cancellable, (src, res) => {
                if (windowClosed || cancellable.is_cancelled() || seq !== cacheLoadSeq)
                    return;
                try {
                    const [ok, bytes] = src.load_contents_finish(res);
                    if (!ok)
                        return;
                    const parsed = JSON.parse(new TextDecoder().decode(bytes));
                    if (parsed && typeof parsed === 'object' && parsed.current) {
                        latestSnap = parsed;
                        updateStatusHeader();
                    }
                } catch (e) {
                    if (e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND)) {
                        if (!latestSnap) {
                            statusRow.title = t('暂无缓存数据', 'No cached data yet');
                            statusRow.subtitle = '';
                        }
                    }
                }
                updateLivePreview();
            });
        };

        const loadConfigIntoUI = (updateForm = true) => {
            runWeatherctlAsync(['get-config'], cancellable, (ok, stdout, stderr) => {
                if (windowClosed)
                    return;
                if (!ok) {
                    statusRow.subtitle = `${t('读取配置失败', 'Config read failed')}: ${stderr.trim()}`;
                    return;
                }
                try {
                    const cfg = JSON.parse(stdout);
                    currentConfig = cfg;
                    if (updateForm) {
                        cityRow.text = cfg.city ?? '';
                        latRow.text = String(cfg.latitude ?? '');
                        lonRow.text = String(cfg.longitude ?? '');
                        tzRow.text = cfg.timezone ?? 'auto';
                        syncingCombos = true;
                        provRow.selected = cfg.provider === 'qweather' ? 1 : 0;
                        const mIdx = OM_MODELS.indexOf(cfg.open_meteo_model ?? 'best_match');
                        omModelRow.selected = mIdx >= 0 ? mIdx : 0;
                        syncingCombos = false;
                        qwHostRow.text = cfg.qweather?.host ?? '';
                        qwKeyRow.text = cfg.qweather?.api_key ?? '';
                        qwLimitSpin.value = cfg.qweather?.monthly_limit ?? 40000;
                        refreshSpin.value = cfg.refresh_minutes ?? 15;
                        alertsSwitch.active = cfg.alerts?.enabled ?? true;
                        alertCooldownSpin.value = cfg.alerts?.cooldown_minutes ?? 180;
                        syncProviderVisibility();
                    }
                    renderSavedLocations();
                    loadCachePreview();
                } catch (e) {
                    statusRow.subtitle = `${t('配置解析异常', 'Config parse error')}: ${e.message}`;
                }
            }, {activeProcs});
        };

        loadConfigIntoUI();
        let settingsSig = settings.connect('changed', (_s, key) => {
            syncCombosFromSettings();
            if (key === 'ui-language') {
                applyLanguage();
            } else {
                updateStatusHeader();
                updateLivePreview();
            }
        });

        // Watch cache directory so atomic rename(tmp -> weather.json) never breaks live sync
        let cacheMonitor = null;
        let monitorSig = 0;
        let monitorDebounce = 0;
        try {
            const cacheDir = Gio.File.new_for_path(getCachePath()).get_parent();
            try {
                cacheDir.make_directory_with_parents(null);
            } catch (e) {
                if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.EXISTS))
                    throw e;
            }
            cacheMonitor = cacheDir.monitor_directory(Gio.FileMonitorFlags.WATCH_MOVES, null);
            monitorSig = cacheMonitor.connect('changed', (_m, file, otherFile, ev) => {
                const name = file?.get_basename();
                const otherName = otherFile?.get_basename();
                if (name !== 'weather.json' && otherName !== 'weather.json')
                    return;
                if (
                    ev === Gio.FileMonitorEvent.CHANGES_DONE_HINT ||
                    ev === Gio.FileMonitorEvent.CREATED ||
                    ev === Gio.FileMonitorEvent.CHANGED ||
                    ev === Gio.FileMonitorEvent.MOVED_IN ||
                    ev === Gio.FileMonitorEvent.RENAMED
                ) {
                    if (monitorDebounce)
                        GLib.source_remove(monitorDebounce);
                    monitorDebounce = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 80, () => {
                        monitorDebounce = 0;
                        loadCachePreview();
                        return GLib.SOURCE_REMOVE;
                    });
                }
            });
        } catch (_e) {
            // ignore monitor failures
        }

        const setConfigBusy = busy => {
            mutatingConfig = busy;
            quickRefreshBtn.sensitive = !busy;
            bookmarkCurBtn.sensitive = !busy;
            autoLocateBtn.sensitive = !busy;
            saveLocBtn.sensitive = !busy;
            saveProvBtn.sensitive = !busy;
            alertsTestBtn.sensitive = !busy;
            alertsSaveBtn.sensitive = !busy;
        };

        bookmarkCurBtn.connect('clicked', () => {
            runBookmarkAction(
                ['locations', 'save-current'],
                t('已收藏当前城市', 'Bookmarked current location')
            );
        });

        alertsTestBtn.connect('clicked', () => {
            if (mutatingConfig)
                return;
            setConfigBusy(true);
            runWeatherctlAsync(
                ['check-alerts', '--send', '--force-test', '--lang', activeLang()],
                cancellable,
                (ok, stdout, stderr) => {
                    if (windowClosed)
                        return;
                    setConfigBusy(false);
                    if (ok)
                        toast(t('已发送测试桌面通知', 'Test desktop notification sent'));
                    else
                        toast(`${t('发送失败', 'Notification failed')}: ${stderr.trim() || stdout.trim()}`);
                },
                {activeProcs}
            );
        });

        alertsSaveBtn.connect('clicked', () => {
            runBookmarkAction(
                [
                    'set-config',
                    '--alerts', alertsSwitch.active ? 'on' : 'off',
                    '--alert-cooldown', String(Math.round(alertCooldownSpin.value)),
                ],
                t('已保存提醒设置', 'Alert settings saved')
            );
        });

        const applyConfig = (args, successMsg, onSuccessExtra = null, stdinText = null) => {
            if (mutatingConfig)
                return;
            setConfigBusy(true);
            runWeatherctlAsync([...args, '--fetch'], cancellable, (ok, stdout, stderr) => {
                if (windowClosed)
                    return;
                setConfigBusy(false);
                if (ok) {
                    loadConfigIntoUI(true);
                    toast(successMsg);
                    if (onSuccessExtra)
                        onSuccessExtra();
                } else {
                    toast(`${t('操作失败', 'Action failed')}: ${stderr.trim() || stdout.trim()}`);
                }
            }, {stdinText, activeProcs});
        };

        quickRefreshBtn.connect('clicked', () => {
            if (mutatingConfig)
                return;
            setConfigBusy(true);
            runWeatherctlAsync(['fetch', '--force'], cancellable, (ok, stdout, stderr) => {
                if (windowClosed)
                    return;
                setConfigBusy(false);
                if (ok) {
                    loadCachePreview();
                    toast(t('已刷新', 'Refreshed'));
                } else {
                    toast(`${t('刷新失败', 'Refresh failed')}: ${stderr.trim() || stdout.trim()}`);
                }
            }, {activeProcs});
        });

        const renderSearchResults = () => {
            if (!lastSearchState)
                return;
            const {query: q, list} = lastSearchState;
            clearListBox(resultsBox);
            if (!Array.isArray(list) || list.length === 0) {
                const emptyRow = new Adw.ActionRow({
                    title: t(`未找到「${q}」`, `No results for "${q}"`),
                    subtitle: t('请尝试上级区县/城市或自定义坐标', 'Try a parent district/city or custom coordinates'),
                    use_markup: false,
                });
                resultsBox.append(emptyRow);
                resultsWrap.visible = true;
                dismissBtn.visible = true;
                return;
            }

            const lang = activeLang();
            for (const item of list.slice(0, 6)) {
                const displayName = lang === 'en'
                    ? (item.name_en || item.name || '')
                    : (item.name_zh || item.name || '');
                const region = [item.admin1, item.country].filter(Boolean).join(' · ');
                const row = new Adw.ActionRow({
                    title: String(displayName),
                    subtitle: `${region}  (${Number(item.latitude ?? 0).toFixed(4)}, ${Number(item.longitude ?? 0).toFixed(4)})`,
                    use_markup: false,
                });
                const bookmarkBtn = new Gtk.Button({
                    icon_name: 'bookmark-new-symbolic',
                    valign: Gtk.Align.CENTER,
                    css_classes: ['flat'],
                    tooltip_text: t('加入收藏', 'Add to bookmarks'),
                });
                bookmarkBtn.connect('clicked', () => {
                    runBookmarkAction(
                        [
                            'locations', 'add',
                            '--city', displayName,
                            '--city-zh', item.name_zh || '',
                            '--city-en', item.name_en || '',
                            '--lat', String(item.latitude),
                            '--lon', String(item.longitude),
                            '--tz', item.timezone || 'auto',
                        ],
                        t(`已收藏 ${displayName}`, `Bookmarked ${displayName}`)
                    );
                });
                const pickBtn = new Gtk.Button({
                    label: t('选择', 'Select'),
                    valign: Gtk.Align.CENTER,
                    css_classes: ['suggested-action'],
                });
                pickBtn.connect('clicked', () => {
                    cityRow.text = displayName;
                    latRow.text = String(item.latitude);
                    lonRow.text = String(item.longitude);
                    tzRow.text = item.timezone || 'auto';
                    const cfgArgs = [
                        'set-config',
                        '--city', displayName,
                        '--city-zh', item.name_zh || '',
                        '--city-en', item.name_en || '',
                        '--lat', String(item.latitude),
                        '--lon', String(item.longitude),
                        '--tz', item.timezone || 'auto',
                    ];
                    applyConfig(
                        cfgArgs,
                        t(`已切换至 ${displayName}`, `Switched to ${displayName}`),
                        () => hideSearchResults(true)
                    );
                });
                row.add_suffix(bookmarkBtn);
                row.add_suffix(pickBtn);
                resultsBox.append(row);
            }
            resultsWrap.visible = true;
            dismissBtn.visible = true;
        };

        const doSearch = () => {
            const q = searchEntry.text.trim();
            if (!q) {
                hideSearchResults(false);
                return;
            }
            searchBtn.sensitive = false;
            clearListBox(resultsBox);

            runWeatherctlAsync(['search-city', '--lang', activeLang(), '--json', '--', q], cancellable, (ok, stdout, stderr) => {
                if (windowClosed)
                    return;
                searchBtn.sensitive = true;
                if (!ok) {
                    toast(`${t('搜索失败', 'Search failed')}: ${stderr.trim()}`);
                    return;
                }
                let list = [];
                try {
                    list = JSON.parse(stdout);
                } catch (_e) {
                    list = [];
                }
                lastSearchState = {query: q, list};
                renderSearchResults();
            }, {activeProcs});
        };
        searchBtn.connect('clicked', doSearch);
        searchEntry.connect('entry-activated', doSearch);

        autoLocateBtn.connect('clicked', () => {
            if (mutatingConfig)
                return;
            setConfigBusy(true);
            runWeatherctlAsync(['auto-locate', '--apply', '--fetch', '--lang', activeLang(), '--json'], cancellable, (ok, stdout, stderr) => {
                if (windowClosed)
                    return;
                setConfigBusy(false);
                if (!ok) {
                    toast(`${t('定位失败', 'Location failed')}: ${stderr.trim() || stdout.trim()}`);
                    return;
                }
                let loc = null;
                try {
                    loc = JSON.parse(stdout);
                } catch (_e) {
                    loc = null;
                }
                hideSearchResults(true);
                loadConfigIntoUI(true);
                toast(loc?.city ? t(`已定位至 ${loc.city}`, `Located: ${loc.city}`) : t('已自动定位', 'Location calibrated'));
            }, {activeProcs});
        });

        saveLocBtn.connect('clicked', () => {
            const targetCity = cityRow.text.trim() || getUiStrings(activeLang()).defaultCity;
            applyConfig(
                [
                    'set-config',
                    '--city', targetCity,
                    '--city-zh', '',
                    '--city-en', '',
                    '--lat', latRow.text.trim(),
                    '--lon', lonRow.text.trim(),
                    '--tz', tzRow.text.trim() || 'auto',
                ],
                t(`已保存坐标（${targetCity}）`, `Saved coordinates (${targetCity})`),
                () => {
                    manualExpander.expanded = false;
                }
            );
        });

        saveProvBtn.connect('clicked', () => {
            const prov = provRow.selected === 1 ? 'qweather' : 'open-meteo';
            const model = OM_MODELS[omModelRow.selected] ?? 'best_match';
            const host = qwHostRow.text.trim();
            const key = qwKeyRow.text.trim();
            if (prov === 'qweather' && !host) {
                toast(t(
                    '请先填写和风专属 API Host（在和风控制台「设置」页复制）',
                    'Please enter your QWeather API Host (from QWeather Console → Settings)'
                ));
                return;
            }
            if (prov === 'qweather' && !key) {
                toast(t(
                    '请先填写和风 API Key',
                    'Please enter your QWeather API Key'
                ));
                return;
            }
            applyConfig(
                [
                    'set-config',
                    '--provider', prov,
                    '--model', model,
                    '--qweather-host', host,
                    '--qweather-key-stdin',
                    '--qweather-monthly-limit', String(Math.round(qwLimitSpin.value)),
                    '--refresh-minutes', String(Math.round(refreshSpin.value)),
                ],
                t('已应用配置', 'Settings applied'),
                null,
                `${key}\n`
            );
        });

        // Clean up signals, subprocesses & monitor on close
        window.connect('close-request', () => {
            windowClosed = true;
            cancellable.cancel();
            for (const proc of activeProcs) {
                try {
                    proc.force_exit();
                } catch (_e) {
                    // process may already have exited
                }
            }
            activeProcs.clear();
            if (settingsSig) {
                settings.disconnect(settingsSig);
                settingsSig = 0;
            }
            if (monitorDebounce) {
                GLib.source_remove(monitorDebounce);
                monitorDebounce = 0;
            }
            if (cacheMonitor) {
                if (monitorSig) {
                    cacheMonitor.disconnect(monitorSig);
                    monitorSig = 0;
                }
                cacheMonitor.cancel();
                cacheMonitor = null;
            }
            return false;
        });
    }
}
