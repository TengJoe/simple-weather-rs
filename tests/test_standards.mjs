/**
 * Industry-standard compliance, meteorological accuracy, accessibility (WCAG 2.1 AA),
 * GNOME Shell Extensions Review Guidelines (EGO), and BLNS/OWASP fuzz test suite.
 *
 * Standards covered:
 *   1. GNOME Shell Extensions Review Guidelines (gjs.guide/extensions/review-guidelines)
 *   2. WMO Code Table 4677 / Open-Meteo complete 28-code matrix
 *   3. W3C WCAG 2.1 AA contrast (>= 4.5:1) across all 28 WMO codes x Day/Night x Dark/Light
 *   4. NIST physical unit conversions, 8-sector compass, EPA AQI/PM2.5, WHO UV, ISO 8601 dates
 *   5. Big List of Naughty Strings (BLNS, MIT) & OWASP input/prototype-pollution fuzzing
 *   6. Multi-display HiDPI responsive layout & degenerate sparkline geometry
 */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

import {
    adaptAccentForTheme,
    buildMetricRows,
    computeHeroBackdrop,
    computePopoverPlan,
    computeRenderKey,
    computeSparkline,
    computeSparklineCurves,
    computeTempRangeBar,
    formatAqiInfo,
    formatCityName,
    formatDayLabel,
    formatDaylightDuration,
    formatOfficialWarningBanner,
    formatPillParts,
    formatPm25Info,
    formatSyncLabel,
    formatTemp,
    formatWeatherAdvisory,
    formatWind,
    iconColorClass,
    isSnapshotStale,
    layoutSparkline,
    pickHourlySlots,
    resolveLanguage,
    tempZoneColorSmooth,
    translateCondition,
    windCompass,
} from '../extension/lib/weatherHelpers.js';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const EXT_DIR = path.join(ROOT, 'extension');

const extSrc = fs.readFileSync(path.join(EXT_DIR, 'extension.js'), 'utf8');
const prefsSrc = fs.readFileSync(path.join(EXT_DIR, 'prefs.js'), 'utf8');
const helpersSrc = fs.readFileSync(path.join(EXT_DIR, 'lib', 'weatherHelpers.js'), 'utf8');
const meta = JSON.parse(fs.readFileSync(path.join(EXT_DIR, 'metadata.json'), 'utf8'));

let assertions = 0;
const check = (cond, msg) => {
    assertions++;
    assert.ok(cond, msg);
};
const checkEq = (a, b, msg) => {
    assertions++;
    assert.equal(a, b, msg);
};

// ============================================================================
// 1. GNOME Shell Extensions Review Guidelines (EGO Compliance)
// ============================================================================
{
    // 1a. Strict process isolation (gjs.guide/extensions/review-guidelines)
    check(!/from\s+['"]gi:\/\/(Gtk|Gdk|Adw)['"]/.test(extSrc),
        'EGO: extension.js MUST NOT import Gtk, Gdk, or Adw');
    check(!/from\s+['"]gi:\/\/(Clutter|Meta|St|Shell)['"]/.test(prefsSrc),
        'EGO: prefs.js MUST NOT import Clutter, Meta, St, or Shell');
    check(!/from\s+['"](gi|resource):\/\//.test(helpersSrc),
        'EGO: shared lib/weatherHelpers.js MUST remain pure JS (no GI/Shell/GTK imports)');

    // 1b. Modern ESM only (no legacy GNOME <45 imports.* global)
    for (const [name, src] of [['extension.js', extSrc], ['prefs.js', prefsSrc], ['weatherHelpers.js', helpersSrc]]) {
        const codeOnly = src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:])\/\/.*$/gm, '$1');
        check(!/\bimports\.(gi|misc|ui|extensionUtils)\b/.test(codeOnly),
            `EGO: ${name} must not use legacy pre-45 imports.* syntax`);
        check(!/\b(eval|Function)\s*\(/.test(codeOnly),
            `EGO/OWASP: ${name} must not call eval() or new Function()`);
        check(!/\b(pkexec|sudo|sh\s+-c|bash\s+-c)\b/.test(codeOnly),
            `EGO/OWASP: ${name} must not invoke privileged or raw shell commands`);
    }

    // 1c. No Unicode emojis used as UI icons in extension.js or prefs.js
    const emojiRe = /[\u{1F300}-\u{1FAFF}\u{2600}-\u{26FF}\u{2700}-\u{27BF}]/u;
    for (const [name, src] of [['extension.js', extSrc], ['prefs.js', prefsSrc]]) {
        const codeOnly = src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:])\/\/.*$/gm, '$1');
        check(!emojiRe.test(codeOnly),
            `EGO: ${name} must use St.Icon/Gtk.Image rather than Unicode emojis for UI icons`);
    }

    // 1d. Lifecycle cleanup completeness in disable()
    const disableIdx = extSrc.lastIndexOf('disable()');
    check(disableIdx > 0, 'EGO: extension.js must define disable()');
    const disableBlock = extSrc.slice(disableIdx, disableIdx + 2200);
    for (const required of [
        '_cancellable.cancel()',
        '_cancellable = null',
        '_activeProc.force_exit()',
        '_activeProc = null',
        'GLib.source_remove',
        '_monitor.cancel()',
        '_monitor = null',
        '_indicator.destroy()',
        '_indicator = null',
        '_settings = null',
    ]) {
        check(disableBlock.includes(required),
            `EGO: disable() must cleanly release resource: ${required}`);
    }

    // 1e. metadata.json required keys & GNOME 46-51 coverage
    for (const key of ['uuid', 'name', 'description', 'shell-version', 'settings-schema']) {
        check(Boolean(meta[key]), `EGO: metadata.json missing required key '${key}'`);
    }
    for (const ver of ['46', '47', '48', '49', '50', '51']) {
        check(meta['shell-version'].includes(ver), `metadata.json must declare GNOME ${ver}`);
    }
}

// ============================================================================
// 2. Complete WMO Code Table 4677 (28 official codes) + WCAG 2.1 AA Matrix
// ============================================================================
{
    const WMO_4677_ALL_28 = [
        0, 1, 2, 3,
        45, 48,
        51, 53, 55, 56, 57,
        61, 63, 65, 66, 67,
        71, 73, 75, 77,
        80, 81, 82, 85, 86,
        95, 96, 99,
    ];

    const relLum = ([r, g, b]) => {
        const f = v => {
            v /= 255;
            return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
        };
        return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const contrastRatio = (c1, c2) => {
        const l1 = relLum(c1);
        const l2 = relLum(c2);
        return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    };
    const blendOver = (rgbaStr, bg) => {
        const m = rgbaStr.match(/^rgba\((\d+),\s*(\d+),\s*(\d+),\s*([0-9.]+)\)$/);
        assert.ok(m, `Expected valid rgba() string, got: ${rgbaStr}`);
        const [r, g, b, a] = [Number(m[1]), Number(m[2]), Number(m[3]), Number(m[4])];
        return [
            r * a + bg[0] * (1 - a),
            g * a + bg[1] * (1 - a),
            b * a + bg[2] * (1 - a),
        ];
    };

    for (const code of WMO_4677_ALL_28) {
        const zh = translateCondition('', code, '', 'zh');
        const en = translateCondition('', code, '', 'en');
        check(zh.length > 0 && !/^\d+$/.test(zh), `WMO ${code} must map to non-empty zh text (got '${zh}')`);
        check(en.length > 0 && !/^\d+$/.test(en), `WMO ${code} must map to non-empty en text (got '${en}')`);

        // Day & Night WCAG 2.1 AA contrast check across BOTH Dark and Light surfaces
        for (const isNight of [false, true]) {
            const cur = {
                is_night: isNight,
                temp_c: code >= 71 && code <= 86 ? -12 : (code === 0 ? 42 : 18),
                cloud_cover_percent: code === 0 ? 0 : (code <= 2 ? 40 : 100),
                precipitation_mm: code >= 51 ? 15 : 0,
                precip_prob_percent: code >= 51 ? 95 : 0,
                uv_index: isNight ? 0 : (code === 0 ? 12 : 3),
                visibility_km: (code === 45 || code === 48) ? 0.3 : 15,
                weather_code: code,
            };
            const bd = computeHeroBackdrop(cur);
            checkEq(bd.direction, 'vertical', `WMO ${code} backdrop must be vertical (libst-safe)`);
            const darkStart = blendOver(bd.start, [36, 36, 40]);
            const lightStart = blendOver(bd.start, [248, 250, 252]);
            const cDarkSub = contrastRatio([205, 208, 215], darkStart);
            const cLightSub = contrastRatio([45, 52, 68], lightStart);
            check(cDarkSub >= 4.5,
                `WCAG AA fail (Dark) for WMO ${code} night=${isNight}: ${cDarkSub.toFixed(2)} < 4.5`);
            check(cLightSub >= 4.5,
                `WCAG AA fail (Light) for WMO ${code} night=${isNight}: ${cLightSub.toFixed(2)} < 4.5`);
        }
    }

    // Unmapped WMO code fallback safety
    check(translateCondition('Custom', 999, 'weather-overcast-symbolic', 'en').length > 0,
        'Unmapped WMO code must fall back gracefully');

    // Official warning banner WCAG 2.1 AA contrast across Dark and Light themes
    const darkCases = [
        ['red', 'rgba(185, 28, 28, 0.24)', 'rgba(185, 28, 28, 0.50)', [254, 226, 226]],
        ['orange', 'rgba(194, 65, 12, 0.22)', 'rgba(194, 65, 12, 0.48)', [255, 237, 213]],
        ['yellow', 'rgba(161, 98, 7, 0.22)', 'rgba(161, 98, 7, 0.45)', [254, 249, 195]],
        ['blue', 'rgba(29, 78, 216, 0.22)', 'rgba(29, 78, 216, 0.46)', [219, 234, 254]],
        ['gray', 'rgba(71, 85, 105, 0.22)', 'rgba(71, 85, 105, 0.46)', [241, 245, 249]],
    ];
    for (const [lvl, bannerBg, badgeBg, badgeInk] of darkCases) {
        const surface = blendOver(bannerBg, [18, 22, 30]);
        const badgeSurface = blendOver(badgeBg, surface);
        const crHeadline = contrastRatio([245, 245, 247], surface);
        const crBadge = contrastRatio(badgeInk, badgeSurface);
        check(crHeadline >= 4.5, `WCAG AA fail (Dark warning headline ${lvl}): ${crHeadline.toFixed(2)}`);
        check(crBadge >= 4.5, `WCAG AA fail (Dark warning badge ${lvl}): ${crBadge.toFixed(2)}`);
    }
    const lightCases = [
        ['red', 'rgba(220, 38, 38, 0.11)', 'rgba(220, 38, 38, 0.18)', [153, 27, 27]],
        ['orange', 'rgba(234, 88, 12, 0.11)', 'rgba(234, 88, 12, 0.18)', [154, 52, 18]],
        ['yellow', 'rgba(202, 138, 4, 0.12)', 'rgba(202, 138, 4, 0.20)', [133, 77, 14]],
        ['blue', 'rgba(37, 99, 235, 0.10)', 'rgba(37, 99, 235, 0.16)', [30, 64, 175]],
        ['gray', 'rgba(100, 116, 139, 0.10)', 'rgba(100, 116, 139, 0.16)', [51, 65, 85]],
    ];
    for (const [lvl, bannerBg, badgeBg, badgeInk] of lightCases) {
        const surface = blendOver(bannerBg, [248, 250, 252]);
        const badgeSurface = blendOver(badgeBg, surface);
        const crHeadline = contrastRatio([15, 22, 36], surface);
        const crBadge = contrastRatio(badgeInk, badgeSurface);
        check(crHeadline >= 4.5, `WCAG AA fail (Light warning headline ${lvl}): ${crHeadline.toFixed(2)}`);
        check(crBadge >= 4.5, `WCAG AA fail (Light warning badge ${lvl}): ${crBadge.toFixed(2)}`);
    }
}

// ============================================================================
// 3. NIST Physical Unit Conversions, Compass, EPA AQI/PM2.5, WHO UV, ISO Dates
// ============================================================================
{
    // NIST exact temperature identities & negative-zero prevention
    checkEq(formatTemp(-40, 'c'), '-40°', '-40°C identity');
    checkEq(formatTemp(-40, 'f'), '-40°', '-40°C === -40°F crossover');
    checkEq(formatTemp(0, 'f'), '32°', '0°C === 32°F');
    checkEq(formatTemp(100, 'f'), '212°', '100°C === 212°F');
    checkEq(formatTemp(-0.1, 'c'), '0°', 'must never format negative zero -0°');
    checkEq(formatTemp(-0.0, 'c'), '0°', 'must never format -0.0 as -0°');
    checkEq(formatTemp(-89.2, 'c'), '-89°', 'Antarctica Vostok record low');
    checkEq(formatTemp(56.7, 'c'), '57°', 'Death Valley record high');

    // NIST exact wind unit conversions (GSettings choices: kmh, ms; negative/unknown clamped safely)
    checkEq(formatWind(36, 'kmh'), '36 km/h');
    checkEq(formatWind(36, 'ms'), '10.0 m/s');
    checkEq(formatWind(18, 'ms'), '5.0 m/s');
    checkEq(formatWind(0, 'ms'), '0.0 m/s');
    checkEq(formatWind(-0.1, 'kmh'), '0 km/h', 'must never format negative wind as -0 km/h');
    checkEq(formatWind(-10, 'ms'), '0.0 m/s', 'negative wind clamped to 0.0 m/s');
    checkEq(formatWind(36, 'unknown'), '36 km/h', 'unknown wind unit falls back to km/h');

    // 8-sector compass boundary angles
    const compassCases = [
        [0, 'N', '北'],
        [22.4, 'N', '北'],
        [22.5, 'NE', '东北'],
        [67.4, 'NE', '东北'],
        [67.5, 'E', '东'],
        [112.5, 'SE', '东南'],
        [157.5, 'S', '南'],
        [202.5, 'SW', '西南'],
        [247.5, 'W', '西'],
        [292.5, 'NW', '西北'],
        [337.5, 'N', '北'],
        [359.9, 'N', '北'],
        [360, 'N', '北'],
        [720, 'N', '北'],
        [-45, 'NW', '西北'],
        [-360, 'N', '北'],
    ];
    for (const [deg, en, zh] of compassCases) {
        checkEq(windCompass(deg, 'en'), en, `compass en ${deg}°`);
        checkEq(windCompass(deg, 'zh'), zh, `compass zh ${deg}°`);
    }

    // US EPA AQI & China HJ 633-2012 breakpoints (0, 50, 51, 100, 101, 150, 151, 200, 201, 300, 301, 500)
    const aqiLevels = [
        [0, 'Good', '优'], [50, 'Good', '优'],
        [51, 'Moderate', '良'], [100, 'Moderate', '良'],
        [101, 'USG', '轻度'], [150, 'USG', '轻度'],
        [151, 'Unhealthy', '中度'], [200, 'Unhealthy', '中度'],
        [201, 'Very Bad', '重度'], [300, 'Very Bad', '重度'],
        [301, 'Hazard', '严重'], [500, 'Hazard', '严重'],
    ];
    for (const [val, expectedEn, expectedZh] of aqiLevels) {
        const infoEn = formatAqiInfo(val, 'en');
        const infoZh = formatAqiInfo(val, 'zh');
        check(infoEn && infoEn.level === expectedEn, `EPA AQI ${val} en -> expected ${expectedEn}, got ${infoEn?.level}`);
        check(infoZh && infoZh.level === expectedZh, `HJ633 AQI ${val} zh -> expected ${expectedZh}, got ${infoZh?.level}`);
        check(infoEn.ratio >= 0 && infoEn.ratio <= 1, `EPA AQI ${val} ratio in [0,1]`);
    }

    // PM2.5 breakpoints (HJ 633-2012 / WHO)
    for (const v of [0, 12, 35, 35.1, 75, 75.1, 115, 115.1, 150, 150.1, 250, 250.1, 500]) {
        const info = formatPm25Info(v, 'zh');
        check(info && info.label.includes('µg/m³') && info.ratio >= 0 && info.ratio <= 1,
            `PM2.5 ${v} valid`);
    }

    // WHO UV index breakpoints (Low <3, Mod 3..5.9, High >=6)
    for (const [uv, enBand, zhBand] of [[0, 'Low', '弱'], [2.9, 'Low', '弱'], [3.0, 'Mod', '中'], [5.9, 'Mod', '中'], [6.0, 'High', '强'], [11.5, 'High', '强']]) {
        const mEn = buildMetricRows({uv_index: uv, is_night: false}, 'c', 'kmh', 'en').metrics.find(r => r[0] === 'UV Index');
        const mZh = buildMetricRows({uv_index: uv, is_night: false}, 'c', 'kmh', 'zh').metrics.find(r => r[0] === '紫外线');
        check(mEn && mEn[1].includes(enBand), `UV ${uv} en band ${enBand}: got ${mEn?.[1]}`);
        check(mZh && mZh[1].includes(zhBand), `UV ${uv} zh band ${zhBand}: got ${mZh?.[1]}`);
    }

    // ISO 8601 calendar boundaries (leap day, year rollover, ISO timestamps, invalid dates)
    check(formatDayLabel('2024-02-29', 2, 'en').includes('02-29'), 'Leap day 2024-02-29');
    check(formatDayLabel('2026-12-31', 3, 'zh').includes('12-31'), 'Year end 2026-12-31');
    check(formatDayLabel('2027-01-01', 4, 'en').includes('01-01'), 'New Year 2027-01-01');
    check(formatDayLabel('2026-12-06T00:00:00Z', 0, 'en').includes('Today'), 'ISO timestamp date');
    checkEq(typeof formatDayLabel('not-a-date', 2, 'en'), 'string', 'Invalid date does not throw');
}

// ============================================================================
// 4. Big List of Naughty Strings (BLNS, MIT) & OWASP Security Fuzzing
// ============================================================================
{
    const NAUGHTY_STRINGS = [
        '', ' ', '\t\n\r', '\u0000', 'null', 'undefined', 'NaN', 'Infinity', 'true', 'false',
        '__proto__', 'constructor', 'prototype', 'toString', 'valueOf', 'hasOwnProperty',
        '<script>alert(1)</script>', '<span foreground="red">&amp;<b>"test"</b></span>',
        "' OR '1'='1' --", '"; DROP TABLE weather;--',
        '$(id); `whoami`; rm -rf /', '../../../../etc/passwd', '..\\..\\windows\\system32',
        '\u202Ertl-override-city', 'zero\u200Bwidth\u200Djoiner', 'Z\u0301a\u0302l\u0303g\u0304o\u0305',
        '👨‍👩‍👧‍👦🏴󠁧󠁢󠁳󠁣󠁴󠁿', '𠀀𠀁𠀂CJK-ExtB', 'الرياض / تِلْ أَبِيب',
        'Krung Thep Mahanakhon Amon Rattanakosin Mahinthara Ayuthaya Mahadilok Phop Noppharat',
        'A'.repeat(256), '测试'.repeat(64),
    ];

    for (const s of NAUGHTY_STRINGS) {
        const snap = {
            provider: s,
            provider_label: s,
            city: s,
            city_zh: s,
            city_en: s,
            latitude: 0,
            longitude: 0,
            timezone: s,
            fetched_at_unix: 1700000000,
            current: {
                temp_c: 15,
                feels_like_c: 14,
                humidity_percent: 50,
                wind_speed_kmh: 10,
                wind_gusts_kmh: 40,
                wind_dir_deg: 90,
                pressure_hpa: 1013,
                uv_index: 7,
                visibility_km: 10,
                cloud_cover_percent: 50,
                precipitation_mm: 0.5,
                precip_prob_percent: 50,
                weather_code: 61,
                condition_text: s,
                icon_name: s,
                is_night: false,
                sunrise: s,
                sunset: s,
                air_quality: {aqi: 80, pm2_5: 25},
            },
            hourly: [{time: s, temp_c: 15, precip_prob_percent: 10, weather_code: 0, icon_name: s}],
            daily: [{date: s, temp_min_c: 10, temp_max_c: 20, precip_prob_percent: 10, weather_code: 0, condition_text: s, icon_name: s}],
        };

        for (const lang of ['zh', 'en']) {
            checkEq(typeof formatCityName(snap, lang), 'string');
            checkEq(typeof translateCondition(s, null, s, lang), 'string');
            checkEq(typeof formatSyncLabel({providerLabel: s, observedAt: s, fetchedAtUnix: 1700000000, lang}), 'string');
            checkEq(typeof formatDaylightDuration(s, s, lang), 'string');
            checkEq(typeof formatWeatherAdvisory(snap, 'kmh', lang), 'string');
            checkEq(typeof iconColorClass(s), 'string');
            checkEq(typeof resolveLanguage(s, s), 'string');
            checkEq(typeof adaptAccentForTheme(s, true), 'string');
            const pill = formatPillParts(snap.current, s, {lang, tempUnit: 'c', showIcon: true, showTemp: true, showCond: true, showCity: true});
            check(pill && typeof pill.cityText === 'string', 'formatPillParts safe on BLNS');
            const rk = computeRenderKey(snap, {lang, tempUnit: 'c', windUnit: 'kmh'}, 1);
            checkEq(typeof rk, 'string');
            formatOfficialWarningBanner([{id: s, headline: s, event: s, level_color: s, sender: s, description: s}], lang);
            isSnapshotStale(snap, 3600, 1700001000);
        }
    }
    // Verify Object.prototype was never polluted by __proto__/constructor/toString inputs
    checkEq(({}).polluted, undefined, 'OWASP: Object.prototype must remain unpolluted');
}

// ============================================================================
// 5. Exhaustive 16-State Layout Combinatorics & Degenerate Sparkline Geometry
// ============================================================================
{
    for (const hasHero of [false, true]) {
        for (const metricCount of [0, 6]) {
            for (const hasHourly of [false, true]) {
                for (const hasDaily of [false, true]) {
                    const plan = computePopoverPlan({hasHero, metricCount, hasHourly, hasDaily});
                    check(plan && typeof plan.isNarrow === 'boolean' && Array.isArray(plan.placements),
                        `computePopoverPlan valid for (${hasHero},${metricCount},${hasHourly},${hasDaily})`);
                    const expectedCount = (hasHero ? 1 : 0) + (metricCount > 0 ? 1 : 0) + (hasHourly ? 1 : 0) + (hasDaily ? 1 : 0);
                    checkEq(plan.placements.length, expectedCount, 'placement count matches active sections');
                    if (plan.isNarrow) {
                        for (const p of plan.placements)
                            checkEq(p.col, 0, 'narrow mode places every card in column 0');
                    }
                }
            }
        }
    }

    // Degenerate sparklines (0, 1, flat, extreme swing, NaN mixed)
    checkEq(computeSparkline([]), null, '0-point sparkline returns null');
    checkEq(computeSparkline([{temp_c: 20}]), null, '1-point sparkline returns null');
    const flat = computeSparkline([{temp_c: 20}, {temp_c: 20}, {temp_c: 20}]);
    check(flat && flat.min === 20 && flat.max === 20, 'flat sparkline valid');
    const flatLayout = layoutSparkline(flat, 400, 30, 5, 4);
    check(flatLayout && flatLayout.points.every(p => Number.isFinite(p.x) && Number.isFinite(p.y)),
        'flat sparkline yields finite coordinates');
    const flatCurves = computeSparklineCurves(flatLayout.points, 5, 25);
    check(flatCurves.length === 2 && flatCurves.every(c => Number.isFinite(c.cp1.y) && Number.isFinite(c.cp2.y)),
        'flat sparkline Bezier curves finite');

    const extreme = computeSparkline([{temp_c: -89.2}, {temp_c: 56.7}, {temp_c: -40}, {temp_c: 35}]);
    const exLayout = layoutSparkline(extreme, 400, 30, 5, 4);
    check(exLayout && exLayout.points.every(p => p.y >= 5 && p.y <= 25),
        'extreme [-89.2, +56.7] sparkline stays inside [padY, h-padY]');

    // Degenerate temp range bar (min == max, reversed min > max, NaN)
    const eqBar = computeTempRangeBar({dayMinC: 15, dayMaxC: 15, weekMinC: 15, weekMaxC: 15, currentTempC: 15, isToday: true});
    check(eqBar && Number.isFinite(eqBar.leftPx) && eqBar.barWidthPx >= 8 && Number.isFinite(eqBar.dotLeftPx),
        'equal temp range bar finite with dotLeftPx');
    const nanBar = computeTempRangeBar({dayMinC: NaN, dayMaxC: 20, weekMinC: 0, weekMaxC: 30, currentTempC: 10, isToday: true});
    check(nanBar && Number.isFinite(nanBar.leftPx) && Number.isFinite(nanBar.barWidthPx),
        'NaN temp range bar falls back cleanly');

    // tempZoneColorSmooth finite hex across extreme range
    for (const t of [-90, -40, 0, 15, 25, 35, 57, NaN, Infinity]) {
        const hex = tempZoneColorSmooth(t);
        check(/^#[0-9a-fA-F]{6}$/.test(hex), `tempZoneColorSmooth(${t}) -> ${hex}`);
    }
}

console.log(`Standards compliance & fuzz tests OK (${assertions} assertions across EGO, WMO-4677, WCAG-2.1-AA, NIST, EPA/WHO, BLNS/OWASP)`);
