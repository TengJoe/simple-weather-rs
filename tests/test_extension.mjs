import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

import {
    adaptAccentForTheme,
    buildMetricRows,
    computeBentoLayout,
    computePopoverPlan,
    computeHeroBackdrop,
    computeRenderKey,
    computeSparkline,
    computeSparklineCurves,
    layoutSparkline,
    computeTempRangeBar,
    formatAqiInfo,
    formatCityName,
    formatDayLabel,
    formatDaylightDuration,
    formatOfficialWarningBanner,
    formatPillParts,
    formatPm25Info,
    formatPressureLabel,
    formatProviderLabel,
    formatSyncLabel,
    formatTemp,
    formatWarningIssuedAt,
    formatWeatherAdvisory,
    formatWind,
    getUiStrings,
    iconColorClass,
    isSnapshotStale,
    pickHourlySlots,
    resolveLanguage,
    tempZoneColor,
    translateCondition,
    windCompass,
} from '../extension/lib/weatherHelpers.js';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const EXT_DIR = path.join(ROOT, 'extension');

// 1. Unit tests for formatting helpers
assert.equal(formatTemp(16.4, 'c'), '16°');
assert.equal(formatTemp(16.6, 'c'), '17°');
assert.equal(formatTemp(0, 'f'), '32°');
assert.equal(formatTemp(20, 'f'), '68°');

// Bilingual city resolution (explicit fields + dictionary fallback)
assert.equal(formatCityName({city: '紐約市'}, 'en'), 'New York');
assert.equal(formatCityName({city: '紐約市'}, 'zh'), '紐約市');
assert.equal(formatCityName({city: '紐約市', city_zh: '纽约市', city_en: 'New York'}, 'en'), 'New York');
assert.equal(formatCityName({city: 'New York', city_zh: '纽约市', city_en: 'New York'}, 'zh'), '纽约市');
assert.equal(formatCityName({city: 'New York'}, 'zh'), '纽约');
assert.equal(formatCityName('CustomTown', 'en'), 'CustomTown');

// Locale priority & null/NaN formatting safety
assert.equal(resolveLanguage('auto', 'en_US,en,zh_CN,zh,C'), 'en');
assert.equal(resolveLanguage('auto', 'zh_CN,zh,en_US,en'), 'zh');
assert.equal(formatTemp(null, 'c'), '--°');
assert.equal(formatTemp(undefined, 'f'), '--°');
assert.equal(formatTemp(NaN, 'c'), '--°');
assert.equal(formatWind(null, 'kmh'), '--');
assert.equal(formatWind(undefined, 'ms'), '--');
assert.equal(windCompass(NaN, 'en'), '');
assert.equal(formatDayLabel('2026-12-08T00:00:00Z', 2, 'en'), '12-08 Tue');
const nanBar = computeTempRangeBar({
    dayMinC: NaN, dayMaxC: undefined, weekMinC: Infinity, weekMaxC: -Infinity, trackWidth: 108,
});
assert.ok(Number.isFinite(nanBar.leftPx) && Number.isFinite(nanBar.barWidthPx));

assert.equal(formatWind(7.4, 'kmh'), '7 km/h');
assert.equal(formatWind(7.2, 'ms'), '2.0 m/s');

assert.equal(windCompass(0), '北');
assert.equal(windCompass(90), '东');
assert.equal(windCompass(180), '南');
assert.equal(windCompass(270), '西');
assert.equal(windCompass(315), '西北');
assert.equal(windCompass(360), '北');

// Every row shares one shape so the column has a single glyph mix.
assert.equal(formatDayLabel('2026-12-03', 0), '12-03 今天');
assert.equal(formatDayLabel('2026-12-04', 1), '12-04 明天');
assert.equal(formatDayLabel('2026-12-05', 2), '12-05 周六');
// All labels are the same visual length: 5 chars of date + 2 of weekday.
for (let i = 0; i < 7; i++) {
    const lbl = formatDayLabel(`2026-12-0${i + 3}`, i);
    assert.equal(lbl.length, 8, `label "${lbl}" must be 8 characters`);
    assert.ok(/^\d{2}-\d{2} 周[日一二三四五六]$|^\d{2}-\d{2} (今天|明天)$/.test(lbl),
        `label "${lbl}" must be "MM-DD 周X"`);
}
// Degenerate input must not throw.
assert.equal(formatDayLabel('', 0), ' 今天');
assert.ok(typeof formatDayLabel(null, 2) === 'string');

// 2. Hourly slot picking tests
const dummyHourly = Array.from({length: 24}, (_, i) => ({label: `${String(i).padStart(2, '0')}:00`}));
assert.equal(pickHourlySlots([], 6).length, 0);
assert.equal(pickHourlySlots(dummyHourly, 6).length, 6);
assert.deepEqual(
    pickHourlySlots(dummyHourly, 6).map(x => x.label),
    ['00:00', '03:00', '06:00', '09:00', '12:00', '15:00']
);
assert.equal(pickHourlySlots(dummyHourly, 8).length, 8);
assert.equal(pickHourlySlots(dummyHourly.slice(0, 3), 6).length, 3);

// 3. Color & theme class mapping
assert.equal(iconColorClass('weather-clear-symbolic'), 'sw-ico-sun');
assert.equal(iconColorClass('weather-clear-night-symbolic'), 'sw-ico-night');
assert.equal(iconColorClass('weather-showers-symbolic'), 'sw-ico-rain');
assert.equal(iconColorClass('weather-storm-symbolic'), 'sw-ico-storm');

// 4. Unified 6-unit Bento grid invariant (N = 0..10: every row sums to 6, and >=2 items/row for N >= 2)
for (let n = 0; n <= 10; n++) {
    const placements = computeBentoLayout(n);
    assert.equal(placements.length, n, `count=${n}`);
    const rowSpans = new Map();
    const rowCounts = new Map();
    for (const p of placements) {
        assert.ok(p.col >= 0 && p.col < 6);
        assert.ok(p.col + p.colSpan <= 6);
        rowSpans.set(p.row, (rowSpans.get(p.row) ?? 0) + p.colSpan);
        rowCounts.set(p.row, (rowCounts.get(p.row) ?? 0) + 1);
    }
    for (const [r, sum] of rowSpans.entries()) {
        assert.equal(sum, 6, `n=${n} row=${r} should span full 6 units (got ${sum})`);
        if (n >= 2)
            assert.ok(rowCounts.get(r) >= 2, `n=${n} row=${r} should have >=2 items (got ${rowCounts.get(r)})`);
    }
}

// 5. Top-bar pill fallback test (never leaves button empty when all toggles off)
const emptyPill = formatPillParts({
    city: '北京',
    tempC: 16,
    conditionText: '阴',
    tempUnit: 'c',
    showIcon: false,
    showTemp: false,
    showCond: false,
    showCity: false,
});
assert.equal(emptyPill.showTemp, true);
assert.equal(emptyPill.tempText, '16°');

// 5b. Apple-style multi-zone thermal bar & today's live temperature dot tests
assert.equal(tempZoneColor(-2), '#5bc0eb');
assert.equal(tempZoneColor(6), '#62a0ea');
assert.equal(tempZoneColor(16), '#57e389');
assert.equal(tempZoneColor(24), '#f6d32d');
assert.equal(tempZoneColor(29), '#ff7800');
assert.equal(tempZoneColor(35), '#e01b24');

const todayBar = computeTempRangeBar({
    dayMinC: 16,
    dayMaxC: 22,
    weekMinC: 4,
    weekMaxC: 29,
    trackWidth: 84,
    dotSize: 8,
    currentTempC: 17,
    isToday: true,
});
assert.ok(todayBar.leftPx > 0 && todayBar.leftPx + todayBar.barWidthPx <= 84);
assert.equal(todayBar.startColor, '#57e389');
assert.equal(todayBar.endColor, '#f6d32d');
assert.ok(todayBar.dotLeftPx !== null);
assert.ok(todayBar.dotLeftPx >= todayBar.leftPx && todayBar.dotLeftPx <= todayBar.leftPx + todayBar.barWidthPx - 8);

const futureBar = computeTempRangeBar({
    dayMinC: 4,
    dayMaxC: 6,
    weekMinC: 4,
    weekMaxC: 29,
    trackWidth: 84,
    dotSize: 8,
    currentTempC: 17,
    isToday: false,
});
assert.equal(futureBar.dotLeftPx, null);
assert.equal(futureBar.leftPx, 0);
assert.ok(futureBar.barWidthPx >= 8);

// 5c. Exhaustive adaptive popover layout & module-toggle boundary tests (all 16 subsets x metric counts)
{
    const emptyPlan = computePopoverPlan({hasHero: false, metricCount: 0, hasHourly: false, hasDaily: false});
    assert.equal(emptyPlan.isNarrow, true);
    assert.deepEqual(emptyPlan.left, []);
    assert.deepEqual(emptyPlan.right, []);
    assert.deepEqual(emptyPlan.placements, []);

    const expectedActive = (h, m, hr, d) => [
        ...(h ? ['hero'] : []),
        ...(m > 0 ? ['metrics'] : []),
        ...(hr ? ['hourly'] : []),
        ...(d ? ['daily'] : []),
    ];

    // Test every single toggle combination (2^4 = 16) across sparse (m=1..3) and full (m=5..7) metric counts
    for (const hasHero of [false, true]) {
        for (const mCount of [0, 3, 5, 7]) {
            for (const hasHourly of [false, true]) {
                for (const hasDaily of [false, true]) {
                    const p = computePopoverPlan({hasHero, metricCount: mCount, hasHourly, hasDaily});
                    const want = expectedActive(hasHero, mCount, hasHourly, hasDaily);
                    const got = [...p.left, ...p.right];
                    assert.equal(got.length, want.length, `card count mismatch for (${hasHero},${mCount},${hasHourly},${hasDaily})`);
                    assert.equal(new Set(got).size, want.length, 'duplicate card in plan');
                    assert.equal(p.placements.length, want.length, 'placements count mismatch');
                    for (const c of want) {
                        assert.ok(got.includes(c), `missing card ${c} in (${hasHero},${mCount},${hasHourly},${hasDaily})`);
                        assert.ok(p.placements.some(pl => pl.key === c), `missing placement for ${c}`);
                    }

                    if (want.length <= 2) {
                        assert.equal(p.isNarrow, true, '0..2 active modules must collapse to single-column narrow mode');
                        assert.deepEqual(p.right, []);
                        for (const pl of p.placements)
                            assert.equal(pl.col, 0);
                    }
                    // Wide multi-slot cards (hourly, daily) must NEVER be squished into the 21em left column when in 2-col mode
                    if (!p.isNarrow) {
                        assert.ok(!p.left.includes('hourly'), `hourly must never sit in narrow left col for (${hasHero},${mCount},${hasHourly},${hasDaily})`);
                        assert.ok(!p.left.includes('daily'), `daily must never sit in narrow left col for (${hasHero},${mCount},${hasHourly},${hasDaily})`);
                        assert.ok(p.left.length > 0 && p.right.length > 0, 'two-column plan must populate both columns');
                    }
                }
            }
        }
    }

    // Strict 2x2 cross alignment when all 4 modules active
    const full4 = computePopoverPlan({hasHero: true, metricCount: 7, hasHourly: true, hasDaily: true});
    assert.equal(full4.isNarrow, false);
    assert.deepEqual(full4.placements, [
        {key: 'hero', col: 0, row: 0, colSpan: 1, rowSpan: 1},
        {key: 'hourly', col: 1, row: 0, colSpan: 1, rowSpan: 1},
        {key: 'metrics', col: 0, row: 1, colSpan: 1, rowSpan: 1},
        {key: 'daily', col: 1, row: 1, colSpan: 1, rowSpan: 1},
    ], 'all 4 active modules must form a strict 2x2 cross grid');

    // Specific 3-module toggle-off expectations (manual shutoff of any one module)
    assert.deepEqual(
        computePopoverPlan({hasHero: false, metricCount: 7, hasHourly: true, hasDaily: true}),
        {
            isNarrow: false,
            left: ['metrics'],
            right: ['hourly', 'daily'],
            placements: [
                {key: 'metrics', col: 0, row: 0, colSpan: 1, rowSpan: 2},
                {key: 'hourly', col: 1, row: 0, colSpan: 1, rowSpan: 1},
                {key: 'daily', col: 1, row: 1, colSpan: 1, rowSpan: 1},
            ],
        },
        'disabling Hero must span Metrics across both right rows'
    );
    assert.deepEqual(
        computePopoverPlan({hasHero: true, metricCount: 0, hasHourly: true, hasDaily: true}),
        {
            isNarrow: true,
            left: ['hero', 'hourly', 'daily'],
            right: [],
            placements: [
                {key: 'hero', col: 0, row: 0, colSpan: 1, rowSpan: 1},
                {key: 'hourly', col: 0, row: 1, colSpan: 1, rowSpan: 1},
                {key: 'daily', col: 0, row: 2, colSpan: 1, rowSpan: 1},
            ],
        },
        'disabling Metrics must stack Hero+Hourly+Daily in single column with zero voids'
    );
    assert.deepEqual(
        computePopoverPlan({hasHero: true, metricCount: 7, hasHourly: false, hasDaily: true}),
        {
            isNarrow: false,
            left: ['hero', 'metrics'],
            right: ['daily'],
            placements: [
                {key: 'hero', col: 0, row: 0, colSpan: 1, rowSpan: 1},
                {key: 'metrics', col: 0, row: 1, colSpan: 1, rowSpan: 1},
                {key: 'daily', col: 1, row: 0, colSpan: 1, rowSpan: 2},
            ],
        },
        'disabling Hourly must span Daily across both left rows'
    );
    assert.deepEqual(
        computePopoverPlan({hasHero: true, metricCount: 7, hasHourly: true, hasDaily: false}),
        {
            isNarrow: true,
            left: ['hero', 'hourly', 'metrics'],
            right: [],
            placements: [
                {key: 'hero', col: 0, row: 0, colSpan: 1, rowSpan: 1},
                {key: 'hourly', col: 0, row: 1, colSpan: 1, rowSpan: 1},
                {key: 'metrics', col: 0, row: 2, colSpan: 1, rowSpan: 1},
            ],
        },
        'disabling Daily must collapse to single column so Hourly never orphans a tall left col'
    );
}

// 5c-2. Hourly temperature sparkline
const sparkSlots = [{temp_c: 21.6}, {temp_c: 20.9}, {temp_c: 25.1}, {temp_c: 28}, {temp_c: 28}, {temp_c: 21}, {temp_c: 16}, {temp_c: 14}];
const sparkData = computeSparkline(sparkSlots);
assert.ok(sparkData, 'computeSparkline must return data for 8 valid slots');
assert.deepEqual(sparkData.temps, [21.6, 20.9, 25.1, 28, 28, 21, 16, 14]);
assert.equal(sparkData.min, 14);
assert.equal(sparkData.max, 28);

// Geometry is a separate step so it can follow the canvas's real size.
// 8 slots, gap 4, width 460 => slotW = (460-28)/8 = 54, stepX = 58,
// centre of slot 0 = 27, centre of slot 7 = 7*58 + 27 = 433.
const spark = layoutSparkline(sparkData, 460, 40, 4, 4);
assert.ok(spark, 'layoutSparkline must return points');
assert.equal(spark.points.length, 8);
assert.ok(Math.abs(spark.points[0].x - 27) < 1e-6, 'first point must be slot 0 centre');
assert.ok(Math.abs(spark.points[7].x - 433) < 1e-6, 'last point must be slot 7 centre');
for (let i = 1; i < 8; i++)
    assert.ok(Math.abs((spark.points[i].x - spark.points[i - 1].x) - 58) < 1e-6, `step ${i} must be 58px`);
// Zero gap degenerates to even spacing.
const noGap = layoutSparkline(sparkData, 460, 40, 4, 0);
assert.ok(Math.abs(noGap.points[0].x - 28.75) < 1e-6);
assert.ok(Math.abs(noGap.points[7].x - 431.25) < 1e-6);
// The line must scale with the canvas, not with a stale measured width.
// This is the regression that made it cover only 68% of the slots.
const wide = layoutSparkline(sparkData, 900, 40, 4, 4);
assert.ok(wide.points[7].x > 800, `last point must follow the wider canvas, got ${wide.points[7].x}`);
// gap stays a fixed pixel value, so slotW absorbs the width change:
// slotW = (900 - 4*7)/8 = 109, centre of slot 7 = 7*113 + 54.5 = 845.5.
assert.ok(Math.abs(wide.points[0].x - 54.5) < 1e-6, 'wide: slot 0 centre');
assert.ok(Math.abs(wide.points[7].x - 845.5) < 1e-6, 'wide: slot 7 centre');
// Every y stays inside the padded box; hottest slot is highest.
for (const pt of spark.points)
    assert.ok(pt.y >= 4 && pt.y <= 36, `y=${pt.y} outside padded height`);
assert.equal(spark.points[3].y, 4);
assert.equal(spark.points[7].y, 36);
// Degenerate inputs.
assert.equal(computeSparkline([]), null);
assert.equal(computeSparkline([{temp_c: 1}]), null);
assert.equal(computeSparkline([{temp_c: 1}, {temp_c: NaN}]), null);
assert.equal(layoutSparkline(null, 460, 40), null);
assert.equal(layoutSparkline(sparkData, 0, 40), null, 'zero width must not divide by zero');
assert.equal(layoutSparkline(sparkData, 460, 0), null);
// A flat series draws a centred line.
const flat = layoutSparkline(computeSparkline([{temp_c: 5}, {temp_c: 5}]), 100, 40, 4, 0);
assert.deepEqual(flat.points, [{x: 25, y: 20}, {x: 75, y: 20}]);

// 5c-3. Weather-driven hero backdrop
// Returns St's safe vertical gradient (direction: 'vertical', start, end).
// Angled gradients (e.g. "163deg") must never be emitted because
// _st_theme_node_ensure_background crashes on them.
const alphaOf = b => Number(b.start.match(/, ([0-9.]+)\)$/)[1]);
const rgbOf = b => {
    const m = b.start.match(/rgba?\((\d+), (\d+), (\d+)/);
    return [Number(m[1]), Number(m[2]), Number(m[3])];
};
const lum = b => { const [r, g, bl] = rgbOf(b); return r * 0.299 + g * 0.587 + bl * 0.114; };
const spread = b => { const [r, g, bl] = rgbOf(b); return Math.max(r, g, bl) - Math.min(r, g, bl); };

// The result must use only safe vertical gradient fields and never carry an angle.
for (const b of [computeHeroBackdrop({temp_c: 20}), computeHeroBackdrop({temp_c: 30, is_night: true})]) {
    assert.equal(b.direction, 'vertical', 'must use safe vertical gradient');
    assert.ok(b.start && b.end && b.color, 'must expose start/end/color');
    assert.equal(b.angle, undefined, 'angle must never be returned');
}

// Cloud cover moves the sky smoothly from clear to overcast.
const clear = computeHeroBackdrop({temp_c: 20, cloud_cover_percent: 0, is_night: false});
const half = computeHeroBackdrop({temp_c: 20, cloud_cover_percent: 50, is_night: false});
const overcast = computeHeroBackdrop({temp_c: 20, cloud_cover_percent: 100, is_night: false});
assert.notEqual(clear.color, half.color, '50% cloud must differ from clear');
assert.notEqual(half.color, overcast.color, 'overcast must differ from 50% cloud');
assert.ok(spread(clear) > spread(overcast), 'clear sky must be more saturated than overcast');

// Rain deepens the tint continuously.
const dry = computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 90, precipitation_mm: 0, is_night: false});
const wet2 = computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 90, precipitation_mm: 2, is_night: false});
const wet10 = computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 90, precipitation_mm: 10, is_night: false});
assert.notEqual(dry.color, wet2.color);
assert.notEqual(wet2.color, wet10.color);
assert.ok(lum(wet10) < lum(dry), 'heavier rain must darken the sky');

// Rain probability alone also greys the sky.
const p0 = computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 60, precip_prob_percent: 0, is_night: false});
const p90 = computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 60, precip_prob_percent: 90, is_night: false});
assert.notEqual(p0.color, p90.color, 'a high chance of rain must affect the sky');

// Fog and snow have their own looks.
const foggy = computeHeroBackdrop({temp_c: 10, cloud_cover_percent: 90, visibility_km: 1, is_night: false});
const snowy = computeHeroBackdrop({temp_c: -3, cloud_cover_percent: 95, precipitation_mm: 2, is_night: false});
assert.notEqual(foggy.color, overcast.color, 'fog must look different from plain overcast');
assert.notEqual(snowy.color, wet2.color, 'snow must look different from rain');

// Temperature shifts the hue.
const coldSky = computeHeroBackdrop({temp_c: -5, cloud_cover_percent: 0, is_night: false});
const hotSky = computeHeroBackdrop({temp_c: 35, cloud_cover_percent: 0, is_night: false});
assert.notEqual(coldSky.color, hotSky.color, 'temperature must shift the hue');

// Night reads as night, and stays blue-dominant (a regression once turned a
// warm evening into a grey card).
const night = computeHeroBackdrop({temp_c: 22, cloud_cover_percent: 0, is_night: true});
assert.notEqual(clear.color, night.color, 'night must differ from day');
{
    const [r, g, b] = rgbOf(night);
    assert.ok(b > r && b > g, `clear night must be blue-dominant, got rgb(${r},${g},${b})`);
}

// The raw WMO code refines what icon_name's seven buckets cannot express.
const wmo = c => computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 90, weather_code: c, is_night: false});
const drizzle = wmo(51);
const heavyRain = wmo(65);
assert.notEqual(drizzle.color, heavyRain.color, 'drizzle and downpour must differ');
assert.ok(lum(heavyRain) < lum(drizzle), 'downpour must be darker than drizzle');
const freezing = wmo(66);
assert.notEqual(freezing.color, heavyRain.color, 'freezing rain must differ from rain');
assert.ok(lum(freezing) > lum(heavyRain), 'freezing rain must be paler than rain');
assert.ok(lum(wmo(99)) < lum(wmo(95)), 'hail must be darker than a plain thunderstorm');
const snowCode = computeHeroBackdrop({temp_c: -4, cloud_cover_percent: 95, weather_code: 73, is_night: false});
assert.ok(lum(snowCode) > lum(wmo(73)), 'snow below freezing must be paler than snow above it');
// A missing code falls back to the continuous fields.
const noCode = computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 90, is_night: false});
const clearCode = computeHeroBackdrop({temp_c: 15, cloud_cover_percent: 90, weather_code: 3, is_night: false});
assert.equal(noCode.color, clearCode.color, 'a neutral code must not change the fallback result');

// Alpha stays restrained so the card never becomes a solid colour block.
for (const b of [clear, half, overcast, foggy, snowy, night]) {
    const a = alphaOf(b);
    assert.ok(a >= 0.10 && a <= 0.55, `alpha ${a} out of range`);
}

// Degenerate input must not throw and must stay in range.
for (const bad of [null, {}, {temp_c: NaN}, {cloud_cover_percent: 500}, {visibility_km: -1}]) {
    const b = computeHeroBackdrop(bad);
    assert.ok(b.color.startsWith('rgba('), 'degenerate input must still return rgba');
    assert.ok(alphaOf(b) >= 0.10 && alphaOf(b) <= 0.55);
}

// 5d. Pressure & daylight duration helpers
assert.equal(formatPressureLabel(1024), '高气压 · 晴稳');
assert.equal(formatPressureLabel(1012), '气压平稳');
assert.equal(formatPressureLabel(998), '低气压 · 易阴雨');
assert.equal(formatDaylightDuration('07:04', '17:31'), '昼长 10时27分');
assert.equal(formatDaylightDuration('--', '17:31'), '');
assert.equal(formatDaylightDuration(null, null, 'en'), '');
assert.equal(formatDaylightDuration('25:70', '01:00', 'en'), '');
assert.equal(formatSyncLabel(null), 'Open-Meteo');
assert.equal(buildMetricRows({humidity_percent: -50, cloud_cover_percent: 250}, 'c', 'kmh', 'zh').metrics[0][1], '0%');
assert.equal(buildMetricRows({humidity_percent: 150, cloud_cover_percent: 250}, 'c', 'kmh', 'zh').metrics[0][1], '100%');

// 5e. Sync vs 15-min station observation timestamp formatting
const syncedSample = new Date(2026, 11, 4, 0, 25, 23);
const unixSample = Math.floor(syncedSample.getTime() / 1000);
assert.equal(
    formatSyncLabel({providerLabel: 'Open-Meteo', observedAt: '2026-12-04T00:15', fetchedAtUnix: unixSample, includeSeconds: false}),
    'Open-Meteo · 同步 00:25 (站报 00:15)'
);
assert.equal(
    formatSyncLabel({providerLabel: 'Open-Meteo', observedAt: '2026-12-04T00:15', fetchedAtUnix: unixSample, includeSeconds: true}),
    'Open-Meteo · 同步 00:25:23 (站报 00:15)'
);
assert.equal(
    formatSyncLabel({providerLabel: 'Open-Meteo', observedAt: '2026-12-04T00:25', fetchedAtUnix: unixSample, includeSeconds: false}),
    'Open-Meteo · 同步 00:25'
);

// 5f. Unified bar-equipped metric row builder (pressure & sunrise/sunset live in Hero)
{
    const fullCur = {
        humidity_percent: 83,
        dew_point_c: 18.8,
        wind_speed_kmh: 12.0,
        wind_gusts_kmh: 22.3,
        wind_dir_deg: 315,
        uv_index: 4.0,
        visibility_km: 10.9,
        precipitation_mm: 0,
        cloud_cover_percent: 25,
        pressure_hpa: 1004.6,
        sunrise: '07:06',
        sunset: '17:32',
    };
    const full = buildMetricRows(fullCur, 'c', 'kmh');
    assert.equal(full.textMetrics.length, 0);
    assert.equal(full.metrics.length, 5);
    assert.deepEqual(
        full.metrics.map(r => r[0]),
        ['湿度', '风力', '紫外线', '气压', '能见度']
    );
    assert.equal(full.metrics[1][1], '西北风 12 km/h');
    assert.equal(full.metrics[3][1], '1005 hPa');
    for (const r of full.metrics)
        assert.ok(typeof r[3] === 'number' && r[3] >= 0 && r[3] <= 1, `metric ${r[0]} must have a 0..1 ratio bar`);

    // Strong gusts (>=30 km/h) surface Gusts row dynamically while calm gusts stay omitted
    const gusty = buildMetricRows({...fullCur, wind_gusts_kmh: 36.2}, 'c', 'kmh');
    assert.deepEqual(gusty.metrics.map(r => r[0]), ['湿度', '风力', '阵风', '紫外线', '气压', '能见度']);
    assert.equal(gusty.metrics[2][1], '36 km/h');

    // Nighttime zero UV (< 1.0) is hidden automatically to eliminate dead-weight rows
    const nightZeroUv = buildMetricRows({...fullCur, is_night: true, uv_index: 0.2}, 'c', 'kmh');
    assert.deepEqual(nightZeroUv.metrics.map(r => r[0]), ['湿度', '风力', '气压', '能见度']);

    // Legacy v1 cache (wind_gusts_kmh = 0, no visibility_km)
    const legacy = buildMetricRows({
        humidity_percent: 70,
        wind_speed_kmh: 7.2,
        wind_gusts_kmh: 0,
        wind_dir_deg: 180,
        uv_index: 1.5,
        precipitation_mm: 0,
        cloud_cover_percent: 60,
        pressure_hpa: 1015,
    }, 'f', 'ms');
    assert.equal(legacy.textMetrics.length, 0);
    assert.deepEqual(legacy.metrics.map(r => r[0]), ['湿度', '风力', '紫外线', '气压', '云量']);
    assert.equal(legacy.metrics[1][1], '南风 2.0 m/s');

    // Active precipitation keeps visibility with its bar in Live Metrics while surfacing precip in advisory
    const rainy = buildMetricRows({
        humidity_percent: 95,
        wind_speed_kmh: 10,
        wind_dir_deg: 0,
        uv_index: 0.5,
        precipitation_mm: 3.4,
        visibility_km: 5.0,
        cloud_cover_percent: 100,
        pressure_hpa: 1002,
    }, 'c', 'kmh');
    assert.equal(rainy.textMetrics.length, 0);
    assert.equal(rainy.metrics[3][0], '气压');
    assert.equal(rainy.metrics[3][1], '1002 hPa');
    assert.equal(rainy.metrics[4][0], '能见度');
    assert.equal(rainy.metrics[4][1], '5.0 km');
    assert.equal(rainy.metrics[4][3], 0.25);
    assert.equal(formatWeatherAdvisory({current: {precipitation_mm: 3.4}}, 'kmh'), '当前降水 3.4 mm · 出行备伞');
    assert.equal(formatWeatherAdvisory({current: {precipitation_mm: 0.04}}, 'kmh'), '', 'trace drizzle rounding to 0.0 mm must not show 0.0 mm rain advisory');

    // Null input must not throw
    assert.equal(buildMetricRows(null).metrics.length, 0);

    // Extreme / NaN / negative boundary inputs must stay finite and clamped within 0..1
    const weird = buildMetricRows({
        humidity_percent: 250,
        dew_point_c: -40,
        wind_speed_kmh: 180,
        wind_gusts_kmh: NaN,
        wind_dir_deg: -45,
        uv_index: 25,
        visibility_km: 120,
        precipitation_mm: -2,
        cloud_cover_percent: 150,
        pressure_hpa: NaN,
    }, 'c', 'kmh');
    for (const row of weird.metrics)
        assert.ok(row[3] >= 0 && row[3] <= 1 && Number.isFinite(row[3]), `clamped ratio out of bounds for ${row[0]}: ${row[3]}`);

    // Quantified PM2.5 (µg/m³) appears in Live Metrics (and avoids duplicate AQI row), falling back to AQI if PM2.5 absent
    const withAqi = buildMetricRows({...fullCur, air_quality: {aqi: 60, pm2_5: 15.1, pm10: 16.5}}, 'c', 'kmh');
    assert.equal(withAqi.textMetrics.length, 0);
    assert.equal(withAqi.metrics.length, 6);
    assert.ok(!withAqi.metrics.some(r => r[0] === '空气'), 'should not duplicate AQI when PM2.5 is quantified');
    const pmRow = withAqi.metrics.find(r => r[0] === 'PM2.5');
    assert.ok(pmRow && pmRow[1] === '15 µg/m³' && pmRow[3] > 0 && pmRow[3] < 1);

    const aqiFallback = buildMetricRows({...fullCur, air_quality: {aqi: 60}}, 'c', 'kmh');
    assert.ok(aqiFallback.metrics.some(r => r[0] === '空气' && r[1] === '60 · 良'));

    let prevRatio = -1;
    for (const [pmVal, zhLevel, enLevel] of [
        [0, '优', 'Clean'],
        [4.2, '优', 'Clean'],
        [15, '优', 'Clean'],
        [15.1, '良', 'Moderate'],
        [35, '良', 'Moderate'],
        [35.1, '轻度', 'USG'],
        [75, '轻度', 'USG'],
        [75.1, '中度', 'Unhealthy'],
        [115, '中度', 'Unhealthy'],
        [115.1, '重度', 'Very Bad'],
        [150, '重度', 'Very Bad'],
        [150.1, '严重', 'Hazard'],
    ]) {
        const zhInfo = formatPm25Info(pmVal, 'zh');
        const enInfo = formatPm25Info(pmVal, 'en');
        assert.equal(zhInfo.level, zhLevel, `PM2.5 zh ${pmVal}`);
        assert.equal(enInfo.level, enLevel, `PM2.5 en ${pmVal}`);
        assert.ok(zhInfo.label.endsWith('µg/m³'));
        assert.ok(zhInfo.ratio >= prevRatio && zhInfo.ratio <= 1, `PM2.5 monotonic ratio at ${pmVal}`);
        prevRatio = zhInfo.ratio;
    }
    assert.equal(formatPm25Info(4.2, 'en').label, '4.2 µg/m³');
    assert.equal(formatPm25Info(4.0, 'en').label, '4 µg/m³');
    assert.equal(formatPm25Info(-1), null);
    assert.equal(formatPm25Info(NaN), null);

    // Exact metric inclusion boundaries: gust >= 30 km/h, night UV >= 1.0, daytime UV always shown
    assert.ok(!buildMetricRows({...fullCur, wind_gusts_kmh: 29.9}, 'c', 'kmh').metrics.some(r => r[0] === '阵风'));
    assert.ok(buildMetricRows({...fullCur, wind_gusts_kmh: 30.0}, 'c', 'kmh').metrics.some(r => r[0] === '阵风'));
    assert.ok(!buildMetricRows({...fullCur, is_night: true, uv_index: 0.9}, 'c', 'kmh').metrics.some(r => r[0] === '紫外线'));
    assert.ok(buildMetricRows({...fullCur, is_night: true, uv_index: 1.0}, 'c', 'kmh').metrics.some(r => r[0] === '紫外线'));
    assert.ok(buildMetricRows({...fullCur, is_night: false, uv_index: 0.0}, 'c', 'kmh').metrics.some(r => r[0] === '紫外线'));
}

// 5f-2. Temp range bar & hourly slot boundary tests (zero-span week, extreme temps, tiny arrays)
{
    const flatWeek = computeTempRangeBar({
        dayMinC: 15,
        dayMaxC: 15,
        weekMinC: 15,
        weekMaxC: 15,
        trackWidth: 108,
        dotSize: 10,
        currentTempC: 15,
        isToday: true,
    });
    assert.ok(flatWeek.leftPx >= 0 && flatWeek.barWidthPx >= 8 && flatWeek.leftPx + flatWeek.barWidthPx <= 108);
    assert.ok(flatWeek.dotLeftPx >= flatWeek.leftPx && flatWeek.dotLeftPx <= flatWeek.leftPx + flatWeek.barWidthPx - 10);

    for (const cnt of [3, 4, 5, 6, 7]) {
        const sliced = Array.from({length: cnt}, (_, i) => ({date: `2026-12-0${i + 1}`, temp_min_c: i, temp_max_c: i + 5}));
        assert.equal(sliced.slice(0, cnt).length, cnt);
    }
    for (const hc of [4, 5, 6, 7, 8]) {
        assert.equal(pickHourlySlots(dummyHourly, hc).length, hc);
    }
}

// 5g. AQI bands, render-key short-circuit, stale check, Bezier sparkline curves, and weather advisory
{
    assert.equal(formatAqiInfo(25).level, '优');
    assert.equal(formatAqiInfo(60).level, '良');
    assert.equal(formatAqiInfo(120).level, '轻度');
    assert.equal(formatAqiInfo(175).level, '中度');
    assert.equal(formatAqiInfo(240).level, '重度');
    assert.equal(formatAqiInfo(350).level, '严重');
    assert.equal(formatAqiInfo(-5), null);
    assert.equal(formatAqiInfo(NaN), null);

    const sampleSnap = {
        fetched_at_unix: 1796511256,
        observed_at: '2026-12-06T06:45',
        city: '北京市',
        current: {temp_c: 20.9, icon_name: 'weather-clear-night-symbolic', uv_index: 0.0, air_quality: {aqi: 60, pm2_5: 15.1}},
        hourly: [{label: '07:00', precip_prob_percent: 10}, {label: '10:00', precip_prob_percent: 65}],
    };
    const st = {tempUnit: 'c', windUnit: 'kmh', showHero: true, showMetrics: true, showHourly: true, hourlyCount: 8, showDaily: true, dailyCount: 7};
    const k1 = computeRenderKey(sampleSnap, st, 0.875);
    const k2 = computeRenderKey({...sampleSnap}, {...st}, 0.875);
    const k3 = computeRenderKey(sampleSnap, {...st, tempUnit: 'f'}, 0.875);
    assert.equal(k1, k2, 'identical snapshot+settings must short-circuit with identical render key');
    assert.notEqual(k1, k3, 'changing unit must invalidate render key');
    assert.notEqual(k1, computeRenderKey({
        ...sampleSnap,
        current: {...sampleSnap.current, air_quality: {aqi: 60, pm2_5: 22.0}},
    }, st, 0.875), 'changing PM2.5 must invalidate render key');
    assert.notEqual(k1, computeRenderKey(sampleSnap, {...st, lang: 'en'}, 0.875), 'changing lang must invalidate render key');
    assert.notEqual(k1, computeRenderKey(sampleSnap, {...st, hourlyCount: 12}, 0.875), 'changing hourlyCount must invalidate render key');
    assert.notEqual(k1, computeRenderKey(sampleSnap, {...st, dailyCount: 5}, 0.875), 'changing dailyCount must invalidate render key');

    assert.equal(isSnapshotStale(1000, 1500, 3600), false);
    assert.equal(isSnapshotStale(1000, 5000, 3600), true);
    assert.equal(isSnapshotStale(0, 5000, 3600), true);

    const curves = computeSparklineCurves(spark.points, 4, 36);
    assert.equal(curves.length, spark.points.length - 1);
    for (const seg of curves) {
        assert.ok(Number.isFinite(seg.cp1.x) && Number.isFinite(seg.cp1.y));
        assert.ok(seg.cp1.y >= 4 && seg.cp1.y <= 36, `cp1.y=${seg.cp1.y} out of bounds`);
        assert.ok(seg.cp2.y >= 4 && seg.cp2.y <= 36, `cp2.y=${seg.cp2.y} out of bounds`);
    }

    const advisory = formatWeatherAdvisory(sampleSnap, 'kmh');
    assert.ok(!advisory.includes('降水概率'), 'Hero advisory must not duplicate hourly precipitation probability');
    assert.equal(advisory, '', 'Normal AQI <= 100 must not clutter Hero footer when Live Metrics covers air quality');
    assert.equal(formatWeatherAdvisory({current: {wind_gusts_kmh: 34.9}}, 'kmh'), '');
    assert.equal(formatWeatherAdvisory({current: {wind_gusts_kmh: 35.0}}, 'kmh'), '阵风偏强 · 35 km/h');
    assert.equal(formatWeatherAdvisory({current: {uv_index: 5.9}}, 'kmh'), '');
    assert.equal(formatWeatherAdvisory({current: {uv_index: 6.0}}, 'kmh'), '紫外线强 (6.0) · 注意防晒');
    assert.equal(formatWeatherAdvisory({current: {air_quality: {aqi: 100}}}, 'kmh'), '');
    assert.equal(
        formatWeatherAdvisory({current: {air_quality: {aqi: 101}}}, 'kmh'),
        '空气轻度 (AQI 101) · 注意防护'
    );
    assert.equal(formatWeatherAdvisory({current: {visibility_km: 3.0}}, 'kmh'), '');
    assert.equal(
        formatWeatherAdvisory({current: {visibility_km: 2.9}}, 'kmh'),
        '低能见度 2.9 km · 注意行车'
    );
    assert.equal(
        formatWeatherAdvisory({
            current: {precipitation_mm: 1.2, wind_gusts_kmh: 50, uv_index: 9, air_quality: {aqi: 180}},
        }, 'kmh', 'en'),
        'Rain 1.2 mm · Umbrella advised',
        'active precipitation must take precedence in Hero advisory'
    );
}

// 5h. Public meteorological benchmarks: US EPA AQI breakpoints, WHO UV bands,
//     cross-year/leap dates, full WMO Hero gradients, and degenerate sparklines
{
    // US EPA AQI exact breakpoint thresholds (0-50, 51-100, 101-150, 151-200, 201-300, 301-500+)
    const epaCases = [
        [0, '优'], [50, '优'],
        [51, '良'], [100, '良'],
        [101, '轻度'], [150, '轻度'],
        [151, '中度'], [200, '中度'],
        [201, '重度'], [300, '重度'],
        [301, '严重'], [500, '严重'], [999, '严重'],
    ];
    let prevRatio = -1;
    for (const [aqi, wantLevel] of epaCases) {
        const info = formatAqiInfo(aqi);
        assert.equal(info.level, wantLevel, `EPA AQI ${aqi}`);
        assert.ok(info.ratio >= prevRatio && info.ratio <= 1, `monotonic AQI ratio at ${aqi}: ${info.ratio}`);
        prevRatio = info.ratio;
    }

    // WHO UV index categories: Low (0-2), Moderate (3-5), High (6-7), Very High (8-10), Extreme (11+)
    const uvLow = buildMetricRows({humidity_percent: 50, wind_speed_kmh: 5, wind_dir_deg: 0, uv_index: 2.9}).metrics;
    const uvMod = buildMetricRows({humidity_percent: 50, wind_speed_kmh: 5, wind_dir_deg: 0, uv_index: 5.9}).metrics;
    const uvHigh6 = buildMetricRows({humidity_percent: 50, wind_speed_kmh: 5, wind_dir_deg: 0, uv_index: 6.0}).metrics;
    const uvHigh6En = buildMetricRows({humidity_percent: 50, wind_speed_kmh: 5, wind_dir_deg: 0, uv_index: 6.5}, 'c', 'kmh', 'en').metrics;
    const uvExt = buildMetricRows({humidity_percent: 50, wind_speed_kmh: 5, wind_dir_deg: 0, uv_index: 14.0}).metrics;
    assert.ok(uvLow.find(r => r[0] === '紫外线')[1].endsWith('弱'));
    assert.ok(uvMod.find(r => r[0] === '紫外线')[1].endsWith('中'));
    assert.ok(uvHigh6.find(r => r[0] === '紫外线')[1].endsWith('强'));
    assert.ok(uvHigh6En.find(r => r[0] === 'UV Index')[1].endsWith('High'));
    assert.equal(uvExt.find(r => r[0] === '紫外线')[3], 1);

    // Cross-year & leap-day daily labels + sub-zero weekly temp range bars
    assert.equal(formatDayLabel('2024-02-29', 2), '02-29 周四');
    assert.equal(formatDayLabel('2027-01-01', 3), '01-01 周五');
    const arcticBar = computeTempRangeBar({
        dayMinC: -42, dayMaxC: -28, weekMinC: -45, weekMaxC: -10,
        trackWidth: 108, dotSize: 10, currentTempC: -35, isToday: true,
    });
    assert.ok(arcticBar.leftPx >= 0 && arcticBar.barWidthPx >= 10);
    assert.ok(arcticBar.dotLeftPx >= arcticBar.leftPx && arcticBar.dotLeftPx <= arcticBar.leftPx + arcticBar.barWidthPx - 10);

    // Full WMO scenario coverage for Hero vertical sky gradients (St safety: vertical only, finite rgba)
    for (const scenario of [
        {weather_code: 0, cloud_cover_percent: 5, temp_c: 34, uv_index: 9, is_night: false},
        {weather_code: 0, cloud_cover_percent: 5, temp_c: 12, uv_index: 0, is_night: true},
        {weather_code: 3, cloud_cover_percent: 100, temp_c: 18, uv_index: 1, is_night: false},
        {weather_code: 48, cloud_cover_percent: 95, visibility_km: 0.3, temp_c: -2, is_night: false},
        {weather_code: 66, cloud_cover_percent: 100, precipitation_mm: 2.5, temp_c: 0, is_night: false},
        {weather_code: 75, cloud_cover_percent: 100, precipitation_mm: 4.0, temp_c: -8, is_night: false},
        {weather_code: 96, cloud_cover_percent: 100, precipitation_mm: 18.0, temp_c: 26, is_night: false},
    ]) {
        const bg = computeHeroBackdrop(scenario);
        assert.equal(bg.direction, 'vertical');
        assert.ok(/^rgba\(\d+, \d+, \d+, 0\.\d{3}\)$/.test(bg.start), `invalid start ${bg.start}`);
        assert.ok(/^rgba\(\d+, \d+, \d+, 0\.\d{3}\)$/.test(bg.end), `invalid end ${bg.end}`);
    }

    // Degenerate sparklines (flat temperature, single point, NaN sample)
    const flatSpark = computeSparkline([{temp_c: 12}, {temp_c: 12}, {temp_c: 12}, {temp_c: 12}]);
    const flatLayout = layoutSparkline(flatSpark, 400, 30, 4, 4);
    assert.equal(flatLayout.points.length, 4);
    assert.ok(flatLayout.points.every(p => p.y === 15), 'flat temps must center vertically');
    assert.equal(computeSparkline([{temp_c: 12}]), null);
    assert.equal(computeSparkline([{temp_c: 12}, {temp_c: NaN}]), null);
}

// 5i. Bilingual (ZH / EN) localization, locale detection, and condition translation
{
    assert.equal(resolveLanguage('auto', 'zh_CN:zh'), 'zh');
    assert.equal(resolveLanguage('auto', 'en_US:en'), 'en');
    assert.equal(resolveLanguage('auto', ''), 'en');
    assert.equal(resolveLanguage('zh', 'en_US'), 'zh');
    assert.equal(resolveLanguage('en', 'zh_CN'), 'en');

    const zhStr = getUiStrings('zh');
    const enStr = getUiStrings('en');
    for (const key of Object.keys(zhStr)) {
        assert.ok(typeof zhStr[key] === 'string' && zhStr[key].length > 0, `empty zh string ${key}`);
        assert.ok(typeof enStr[key] === 'string' && enStr[key].length > 0, `empty en string ${key}`);
    }
    assert.equal(enStr.metricsTitle, 'Live Metrics');
    assert.equal(enStr.dailyTitle, 'Forecast');

    assert.equal(formatProviderLabel('和风天气', 'en'), 'QWeather');
    assert.equal(formatProviderLabel('QWeather', 'zh'), '和风天气');

    assert.equal(translateCondition('晴间少云', 1, 'weather-clear-symbolic', 'en'), 'Mostly Clear');
    assert.equal(translateCondition('毛毛雨', 51, 'weather-showers-scattered-symbolic', 'en'), 'Drizzle');
    assert.equal(translateCondition('冰雹雷暴', 99, 'weather-storm-symbolic', 'en'), 'Hail Storm');
    assert.equal(translateCondition('Light Rain', null, 'weather-showers-scattered-symbolic', 'zh'), '小雨');
    assert.equal(translateCondition('', 65, 'weather-showers-symbolic', 'en'), 'Heavy Rain');

    assert.equal(windCompass(225, 'en'), 'SW');
    assert.equal(formatDayLabel('2026-12-06', 0, 'en'), '12-06 Today');
    assert.equal(formatDayLabel('2026-12-07', 1, 'en'), '12-07 Tmw');
    assert.equal(formatDayLabel('2026-12-08', 2, 'en'), '12-08 Tue');
    assert.equal(formatAqiInfo(60, 'en').level, 'Moderate');
    assert.equal(formatAqiInfo(120, 'en').level, 'USG');
    assert.equal(formatDaylightDuration('07:06', '17:32', 'en'), 'Daylight 10h 26m');
    assert.equal(formatPressureLabel(1025, 'en'), 'High · Fair');

    const syncEn = formatSyncLabel({
        providerLabel: '和风天气',
        observedAt: '2026-12-06T09:15',
        fetchedAtUnix: 1796519700,
        lang: 'en',
    });
    assert.ok(syncEn.startsWith('QWeather · Synced '), `unexpected syncEn: ${syncEn}`);

    const enMetrics = buildMetricRows({
        humidity_percent: 82,
        dew_point_c: 19,
        wind_speed_kmh: 12,
        wind_gusts_kmh: 22,
        wind_dir_deg: 135,
        uv_index: 4.5,
        pressure_hpa: 1005.4,
        visibility_km: 12.0,
        air_quality: {aqi: 61, pm2_5: 18},
    }, 'c', 'kmh', 'en').metrics;
    assert.deepEqual(
        enMetrics.map(r => r[0]),
        ['Humidity', 'Wind', 'UV Index', 'PM2.5', 'Pressure', 'Visibility']
    );
    assert.equal(enMetrics[1][1], 'SE 12 km/h');
    assert.equal(enMetrics[2][1], '4.5 · Mod');
    assert.equal(enMetrics[3][1], '18 µg/m³');
    assert.equal(enMetrics[4][1], '1005 hPa');

    assert.equal(
        formatWeatherAdvisory({current: {precipitation_mm: 2.5}}, 'kmh', 'en'),
        'Rain 2.5 mm · Umbrella advised'
    );
    assert.equal(
        formatWeatherAdvisory({current: {air_quality: {aqi: 61, pm2_5: 21}}}, 'kmh', 'en'),
        ''
    );
    assert.equal(
        formatWeatherAdvisory({current: {air_quality: {aqi: 135}}}, 'kmh', 'en'),
        'Air USG (AQI 135) · Limit outdoor'
    );

    const kZh = computeRenderKey({city: '北京', current: {temp_c: 20}}, {lang: 'zh'}, 0.875);
    const kEn = computeRenderKey({city: '北京', current: {temp_c: 20}}, {lang: 'en'}, 0.875);
    assert.notEqual(kZh, kEn, 'switching UI language must invalidate render key');

    // Saved locations & active_location_index must invalidate render key
    const kLoc0 = computeRenderKey({
        city: '北京',
        active_location_index: 0,
        saved_locations: [{city: '北京'}, {city: '东京'}],
        current: {temp_c: 20},
    }, {lang: 'zh'}, 0.875);
    const kLoc1 = computeRenderKey({
        city: '北京',
        active_location_index: 1,
        saved_locations: [{city: '北京'}, {city: '东京'}],
        current: {temp_c: 20},
    }, {lang: 'zh'}, 0.875);
    const kLocAdded = computeRenderKey({
        city: '北京',
        active_location_index: 0,
        saved_locations: [{city: '北京'}, {city: '东京'}, {city: '伦敦'}],
        current: {temp_c: 20},
    }, {lang: 'zh'}, 0.875);
    assert.notEqual(kLoc0, kLoc1, 'changing active_location_index must invalidate render key');
    assert.notEqual(kLoc0, kLocAdded, 'adding a saved location must invalidate render key');
    assert.equal(zhStr.switching, '切换中…');
    assert.equal(enStr.switching, 'Switching…');
    assert.ok(zhStr.a11ySwitchCity && enStr.a11ySwitchCity);
}

// 6. Metadata & GSettings schema contract check
const meta = JSON.parse(fs.readFileSync(path.join(EXT_DIR, 'metadata.json'), 'utf8'));
assert.equal(meta.uuid, 'simple-weather-rs@TengJoe.github.io');
assert.ok(Array.isArray(meta['shell-version']) && meta['shell-version'].includes('51'));
assert.equal(meta['settings-schema'], 'org.gnome.shell.extensions.simple-weather-rs');

const xmlPath = path.join(EXT_DIR, 'schemas', `${meta['settings-schema']}.gschema.xml`);
const xml = fs.readFileSync(xmlPath, 'utf8');
assert.ok(xml.includes(`id="${meta['settings-schema']}"`));
const schemaKeys = new Set([...xml.matchAll(/<key\s+name="([^"]+)"/g)].map(m => m[1]));
assert.ok(schemaKeys.size >= 12, `expected >=12 schema keys, got ${schemaKeys.size}`);
for (const k of schemaKeys)
    assert.ok(!k.startsWith('metric-'), `removed legacy metric toggle key should not exist: ${k}`);

for (const jsFile of ['extension.js', 'prefs.js']) {
    const code = fs.readFileSync(path.join(EXT_DIR, jsFile), 'utf8');
    // Match settings.get_*(key), settings.set_*(key, ...), settings.bind(key, ...), settings.reset(key)
    const directKeys = [...code.matchAll(/settings\.(?:get|set|reset|bind)(?:_[a-z]+)?\(\s*'([^']+)'/g)].map(m => m[1]);
    for (const k of directKeys)
        assert.ok(schemaKeys.has(k), `${jsFile} references missing GSettings key '${k}'`);
}

// Verify prefs.js strictly defines 2 Adw.PreferencesPage tabs (位置与数据源 + 顶栏与显示)
const prefsCode = fs.readFileSync(path.join(EXT_DIR, 'prefs.js'), 'utf8');
const pageMatches = [...prefsCode.matchAll(/new\s+Adw\.PreferencesPage\(/g)];
assert.equal(pageMatches.length, 2, `prefs.js should have exactly 2 PreferencesPages, got ${pageMatches.length}`);

// 6b. St.BoxLayout has no `spacing` GObject property — it is a construct-only
// constructor argument in GNOME Shell 51. Assigning to it at runtime threw
// "No property spacing on StBoxLayout" (2026-12-06, 12 occurrences) when the
// popover was opened. Guard both the constructor form and runtime assignment.
//
// Allowed: Clutter.GridLayout column_spacing/row_spacing (real properties).
// Forbidden: `spacing` anywhere on a St.BoxLayout, and any `.spacing =` /
// `.spacing:` whose target is a St.BoxLayout's layout_manager.
const extCode = fs.readFileSync(path.join(EXT_DIR, 'extension.js'), 'utf8');

for (const [name, code] of [['extension.js', extCode], ['prefs.js', prefsCode]]) {
    // Find each `new St.BoxLayout({ ... })` literal and check its property list.
    for (const m of code.matchAll(/new\s+St\.BoxLayout\(\s*\{/g)) {
        const start = m.index + m[0].length;
        let depth = 1;
        let end = start;
        while (end < code.length && depth > 0) {
            const ch = code[end];
            if (ch === '{') depth++;
            else if (ch === '}') depth--;
            end++;
        }
        const body = code.slice(start, end - 1);
        assert.ok(
            !/^\s*spacing\s*:/m.test(body),
            `${name}: St.BoxLayout constructed with a 'spacing' property — it is ` +
            `construct-only and throws "No property spacing on StBoxLayout"`,
        );
    }

    // Runtime assignment `.spacing =` is only safe on a real property; there is
    // no such property on St.BoxLayout, so forbid it outright.
    for (const m of code.matchAll(/\.spacing\s*=/g)) {
        const line = code.slice(0, m.index).split('\n').length;
        assert.fail(
            `${name}:${line}: runtime '.spacing =' assignment — St.BoxLayout has no ` +
            `such property (use column_spacing/row_spacing on Clutter.GridLayout)`,
        );
    }
}

// 6c. Clutter.GridLayout spacing must stay a constructor argument or a runtime
// property assignment on the grid's own layout_manager — never a bare St actor.
assert.ok(
    /new\s+Clutter\.GridLayout\(\s*\{[^}]*column_spacing/s.test(extCode),
    'expected a Clutter.GridLayout constructed with column_spacing',
);

// 7. Verify every icon name referenced in Rust/JS exists in system icon themes (Adwaita or Papirus)
const iconNames = new Set();
const scanFiles = [
    path.join(ROOT, 'src', 'model.rs'),
    path.join(EXT_DIR, 'extension.js'),
    path.join(EXT_DIR, 'lib', 'weatherHelpers.js'),
    path.join(EXT_DIR, 'prefs.js'),
];
for (const fp of scanFiles) {
    const txt = fs.readFileSync(fp, 'utf8');
    for (const m of txt.matchAll(/['"]([a-z0-9-]+-symbolic)['"]/g))
        iconNames.add(m[1]);
}

const iconRoots = ['/usr/share/icons/Adwaita', '/usr/share/icons/Papirus-Dark', '/usr/share/icons/Papirus'];
const availableIcons = new Set();
function walkIcons(dir) {
    if (!fs.existsSync(dir))
        return;
    for (const entry of fs.readdirSync(dir, {withFileTypes: true})) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory())
            walkIcons(full);
        else if (entry.name.endsWith('-symbolic.svg'))
            availableIcons.add(entry.name.replace(/\.svg$/, ''));
    }
}
for (const r of iconRoots)
    walkIcons(r);

for (const ic of iconNames)
    assert.ok(availableIcons.has(ic), `Referenced symbolic icon '${ic}' not found in Adwaita/Papirus`);

// 8. Verify every weather-*-symbolic icon in model.rs has a bundled custom multi-tone SVG
const modelTxt = fs.readFileSync(path.join(ROOT, 'src', 'model.rs'), 'utf8');
const weatherIcons = [...new Set([...modelTxt.matchAll(/"(weather-[a-z0-9-]+-symbolic)"/g)].map(m => m[1]))];
assert.ok(weatherIcons.length >= 10, `expected >=10 weather icons in model.rs, got ${weatherIcons.length}`);
for (const wIcon of weatherIcons) {
    const svgFile = path.join(EXT_DIR, 'icons', `${wIcon.replace(/-symbolic$/, '')}.svg`);
    assert.ok(fs.existsSync(svgFile), `Missing custom weather SVG: ${svgFile}`);
    const svgTxt = fs.readFileSync(svgFile, 'utf8');
    assert.ok(!/<ellipse\b/i.test(svgTxt), `${path.basename(svgFile)} should use clean macOS layered fills without glossy <ellipse> highlights`);
    assert.ok(!/<radialGradient\b/i.test(svgTxt), `${path.basename(svgFile)} should avoid outer radial halo gradients`);
}

// ============================================================
// 9. Crash-regression guards
// ============================================================
// Two bugs brought the whole shell down. These checks fail the suite if
// either returns, so the regression cannot ship again.
const extSrc = fs.readFileSync(path.join(EXT_DIR, 'extension.js'), 'utf8');
const prefsSrc = fs.readFileSync(path.join(EXT_DIR, 'prefs.js'), 'utf8');
const cssSrc = fs.readFileSync(path.join(EXT_DIR, 'stylesheet.css'), 'utf8');
const cssDarkSrc = fs.readFileSync(path.join(EXT_DIR, 'stylesheet-dark.css'), 'utf8');
const cssLightSrc = fs.readFileSync(path.join(EXT_DIR, 'stylesheet-light.css'), 'utf8');
const helpersSrc = fs.readFileSync(path.join(EXT_DIR, 'lib', 'weatherHelpers.js'), 'utf8');

// 9a. Cairo in GJS is camelCase. snake_case calls throw TypeError, and the
// shell then segfaults inside libst. (Root cause #1.)
const snakeCairo = [...extSrc.matchAll(/\bcr\.(set_line_\w+|set_source_\w+|move_to|line_to|new_path|close_path|set_font\w*)\s*\(/g)];
assert.equal(snakeCairo.length, 0,
    `Cairo snake_case call(s) found: ${snakeCairo.map(m => m[1]).join(', ')} — GJS uses camelCase (setLineWidth, setSourceRGBA, moveTo)`);

// 9b. Every get_context() must be released with $dispose().
{
    // Strip comments first: the doc comments mention $dispose() in prose.
    const codeOnly = extSrc
        .replace(/\/\*[\s\S]*?\*\//g, '')
        .replace(/(^|[^:])\/\/.*$/gm, '$1');
    const ctxCalls = (codeOnly.match(/get_context\(/g) ?? []).length;
    const disposes = (codeOnly.match(/\$dispose\(/g) ?? []).length;
    assert.equal(ctxCalls, disposes,
        `get_context() called ${ctxCalls}x but $dispose() only ${disposes}x — every context must be released`);
    // ...and released inside a finally, so a throw cannot skip it.
    assert.ok(/finally\s*\{\s*[^}]*\$dispose\(\)/s.test(extSrc),
        '$dispose() must sit in a finally block');
}

// 9c. St only accepts horizontal / vertical for background-gradient-direction.
// Any other value is rejected inside _st_theme_node_ensure_background, which is
// exactly where the shell segfaulted. (Root cause #2.)
for (const [name, src] of [
    ['extension.js', extSrc],
    ['stylesheet.css', cssSrc],
    ['stylesheet-dark.css', cssDarkSrc],
    ['stylesheet-light.css', cssLightSrc],
]) {
    const values = [...src.matchAll(/background-gradient-direction:\s*([^;`'"\n]+)/g)].map(m => m[1].trim());
    for (const v of values) {
        const literal = v.replace(/^\$\{[^}]*\}$/, '<<dynamic>>');
        assert.ok(['horizontal', 'vertical', '<<dynamic>>'].includes(literal),
            `${name}: background-gradient-direction "${v}" — St accepts only horizontal or vertical`);
    }
}
// The dynamic one must come from backdrop.direction, never an angle.
assert.ok(!/backdrop\.angle/.test(extSrc), 'backdrop.angle must not be used (St has no angled gradients)');
assert.ok(!/\bangle\b\s*:/.test(helpersSrc), 'computeHeroBackdrop must not return an angle');

// 9d. Properties St does not implement are silently dropped; using them means
// the intended styling never applied, and global panel selectors leak into GNOME's clock.
for (const [name, src] of [
    ['stylesheet.css', cssSrc],
    ['stylesheet-dark.css', cssDarkSrc],
    ['stylesheet-light.css', cssLightSrc],
]) {
    assert.equal((src.match(/font-variant-numeric/g) ?? []).length, 0,
        `${name}: font-variant-numeric is not a St property`);
    assert.equal((src.match(/^\s*line-height\s*:/gm) ?? []).length, 0,
        `${name}: line-height is not a St property`);
    assert.equal((src.match(/^\s*opacity\s*:/gm) ?? []).length, 0,
        `${name}: CSS opacity is not a St property; use rgba() colors or Clutter actor opacity`);
    assert.ok(!/#panel\s+#panelCenter\s+\.panel-button/.test(src),
        `${name} must not style GNOME Shell #panelCenter .panel-button globally`);
}
// 9d-light. Light stylesheet must use dark ink on popover text and inherit panel text color.
assert.ok(!/\.sw-popover-root\s*\{[^}]*color:\s*rgba\(\s*255\s*,\s*255\s*,\s*255/.test(cssLightSrc),
    'stylesheet-light.css .sw-popover-root must use dark ink, not white');
assert.ok(!/#panel\s+\.sw-panel-btn\s+\.sw-panel-city\s*\{[^}]*color:\s*rgba\(\s*255/.test(cssLightSrc),
    'stylesheet-light.css .sw-panel-city must inherit panel text color, not force white');
assert.ok(!/\.sw-metric-ico\s*\{[^}]*icon-shadow/.test(cssLightSrc),
    'stylesheet-light.css .sw-metric-ico must not blur thin symbolic icons with icon-shadow');
assert.equal(adaptAccentForTheme('#f6d32d', false), '#f6d32d', 'dark theme keeps original accent hex');
assert.equal(adaptAccentForTheme('#f6d32d', true), '#b45309', 'light theme darkens pale yellow accent');
assert.equal(adaptAccentForTheme('#c4b5fd', true), '#7c3aed', 'light theme deepens pale lavender pressure icon');
assert.ok(!/_heroSunIcon\.icon_size\s*=/.test(extSrc) && !/_cityPin\.icon_size\s*=/.test(extSrc),
    'extension.js must let CSS icon-size control _cityPin and _heroSunIcon instead of overriding in JS');
assert.ok(/find_program_in_path\('weatherctl'\)/.test(extSrc) && /find_program_in_path\('weatherctl'\)/.test(prefsSrc),
    'extension.js and prefs.js must discover weatherctl via PATH as well as user libexec');
assert.ok(/typeof settings\.get_reduced_motion === 'function'/.test(extSrc) && /St\.ThemeContext\.get_for_stage/.test(extSrc),
    'extension.js must feature-detect GNOME 50/51 reduced-motion API and subscribe to ThemeContext::changed');

// 9g. WCAG AA (>= 4.5:1) Hero contrast matrix across extreme weather conditions in Dark & Light modes
{
    const relLum = ([r, g, b]) => {
        const f = v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
        return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const contrast = (c1, c2) => {
        const l1 = relLum(c1), l2 = relLum(c2);
        return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    };
    const blend = (rgbaStr, bg) => {
        const m = rgbaStr.match(/rgba\((\d+),\s*(\d+),\s*(\d+),\s*([0-9.]+)\)/);
        assert.ok(m, `invalid rgba string: ${rgbaStr}`);
        const [r, g, b, a] = [Number(m[1]), Number(m[2]), Number(m[3]), Number(m[4])];
        return [r * a + bg[0] * (1 - a), g * a + bg[1] * (1 - a), b * a + bg[2] * (1 - a)];
    };
    const extremeCurs = [
        {is_night: false, temp_c: 52, cloud_cover_percent: 0, uv_index: 14, visibility_km: 25, weather_code: 0},
        {is_night: true, temp_c: -45, cloud_cover_percent: 0, uv_index: 0, visibility_km: 25, weather_code: 0},
        {is_night: false, temp_c: -15, cloud_cover_percent: 100, precipitation_mm: 12, precip_prob_percent: 100, weather_code: 75},
        {is_night: false, temp_c: 5, cloud_cover_percent: 100, visibility_km: 0.2, weather_code: 45},
        {is_night: true, temp_c: 18, cloud_cover_percent: 100, precipitation_mm: 35, precip_prob_percent: 100, weather_code: 99},
    ];
    for (const cur of extremeCurs) {
        const bd = computeHeroBackdrop(cur);
        const darkRatio = contrast([205, 208, 215], blend(bd.start, [36, 36, 40]));
        const lightRatio = contrast([45, 52, 68], blend(bd.start, [248, 250, 252]));
        assert.ok(darkRatio >= 4.5, `Dark mode hero subtext contrast ${darkRatio.toFixed(2)} < 4.5 for code=${cur.weather_code}`);
        assert.ok(lightRatio >= 4.5, `Light mode hero subtext contrast ${lightRatio.toFixed(2)} < 4.5 for code=${cur.weather_code}`);
    }
}

// 9e. Perpetual animations burn the GPU for as long as the popover is open.
assert.equal((extSrc.match(/repeat_count:\s*-1/g) ?? []).length, 0,
    'no infinite transitions: they run until the actor dies');

// 9f. Never block GNOME Shell / GTK main thread on synchronous disk reads; keep prefs safe.
assert.equal((extSrc.match(/load_contents\(/g) ?? []).length, 0,
    'extension.js must use load_contents_async, never synchronous load_contents()');
assert.equal((prefsSrc.match(/load_contents\(/g) ?? []).length, 0,
    'prefs.js must use load_contents_async, never synchronous load_contents()');
assert.ok(!/quickRefreshBtn\.connect\([^]*?--locate/.test(prefsSrc.slice(prefsSrc.indexOf('quickRefreshBtn.connect'), prefsSrc.indexOf('const doSearch'))),
    'prefs.js Refresh Now button must not pass --locate and overwrite manual cities');
assert.ok(prefsSrc.includes("'--qweather-key-stdin'") && !prefsSrc.includes("'--qweather-key',"),
    'prefs.js must pass QWeather API key via --qweather-key-stdin, never argv');
assert.ok(/use_markup:\s*false/.test(prefsSrc) && /syncCombosFromSettings/.test(prefsSrc) && /renderSearchResults/.test(prefsSrc),
    'prefs.js must disable Pango markup on dynamic rows/toasts, sync ComboRows, and re-localize search results');
assert.ok(/activeProcs/.test(prefsSrc) && /proc\.force_exit\(\)/.test(prefsSrc),
    'prefs.js must terminate active weatherctl subprocesses on close-request');
assert.ok(/force_exit\(\)/.test(extSrc) && /this\._resetEnterMotion\(\)/.test(extSrc),
    'extension.js must terminate active subprocesses on disable and reset enter motion before re-attaching cards');
assert.ok(/Clutter\.ClickGesture/.test(extSrc) && /--max-age-secs/.test(extSrc) && /_loadSeq/.test(extSrc),
    'extension.js must use ClickGesture for middle-click, align --max-age-secs with STALE_SECONDS, and guard async cache order');
assert.ok(!/sw-control-sep|sw-hero-cloud/.test(extSrc) && !/sw-metric-bar-slot/.test(cssSrc),
    'dead CSS classes/widgets must stay removed');

// 9g. Empty hourly/daily data must hide cards and avoid fixed bloat min-height on .sw-card.
assert.ok(/this\._hourlySection\.visible\s*=\s*hasHourly/.test(extSrc),
    'hourly section visibility must check hasHourly (showHourly && slots > 0)');
assert.ok(/this\._dailySection\.visible\s*=\s*hasDaily/.test(extSrc),
    'daily section visibility must check hasDaily (showDaily && rows > 0)');
assert.ok(!/\.sw-card\s*\{[^}]*min-height/s.test(cssSrc),
    '.sw-card must not enforce a fixed min-height that bloats sparse 3-day or 4-metric cards');
assert.ok(/if\s*\(twoCols\)/.test(extSrc) && /this\._metricsFrame\.y_expand\s*=\s*false/.test(extSrc),
    'extension.js must reset y_expand flags before balancing two-column plans');
assert.ok(
    /for\s*\(const cell of this\._metricsGrid\.get_children\(\)\)\s*cell\.y_expand\s*=\s*false/.test(extSrc) &&
    /if\s*\(p\.key === 'metrics'\)\s*\{[^}]*this\._metricsGrid\.y_align\s*=\s*Clutter\.ActorAlign\.CENTER/s.test(extSrc),
    'extension.js must center _metricsGrid cleanly without expanding per-row metric cells'
);

// 9h. libst uses content-box sizing: card width + 2*hPadding + crossGap must never overflow .sw-popover-root.
{
    const rootW = Number(cssSrc.match(/\.sw-popover-root\s*\{[^}]*\bwidth:\s*([0-9.]+)em/s)?.[1]);
    const narrowW = Number(cssSrc.match(/\.sw-popover-narrow\s*\{[^}]*\bwidth:\s*([0-9.]+)em/s)?.[1]);
    const leftW = Number(cssSrc.match(/\.sw-col-left-card\s*\{[^}]*\bwidth:\s*([0-9.]+)em/s)?.[1]);
    const rightW = Number(cssSrc.match(/\.sw-col-right-card\s*\{[^}]*\bwidth:\s*([0-9.]+)em/s)?.[1]);
    const narrowCardW = Number(cssSrc.match(/\.sw-popover-narrow\s+\.sw-col-left-card[^}]*\bwidth:\s*([0-9.]+)em/s)?.[1]);
    const dailyDayW = Number(cssSrc.match(/\.sw-daily-day\s*\{[^}]*\bwidth:\s*([0-9.]+)em/s)?.[1]);
    const dailyDateW = Number(cssSrc.match(/\.sw-daily-date\s*\{[^}]*\bwidth:\s*([0-9.]+)em/s)?.[1]);
    const cardPadMatch = cssSrc.match(/\.sw-section-card\s*\{[^}]*\bpadding:\s*[0-9.]+em\s+([0-9.]+)em/s);
    const cardHPad = Number(cardPadMatch?.[1]) * 2;
    const crossGapEm = 0.7143;
    const wideSum = leftW + cardHPad + crossGapEm + rightW + cardHPad;
    assert.ok(Math.abs(wideSum - rootW) < 0.05, `2-col outer sum (${wideSum.toFixed(4)}em) must match .sw-popover-root content width (${rootW}em)`);
    assert.ok(Math.abs(narrowCardW + cardHPad - narrowW) < 0.05, `narrow outer card width must match .sw-popover-narrow (${narrowW}em)`);
    assert.ok(dailyDayW >= 6.4, `.sw-daily-day (${dailyDayW}em) must be >= 6.4em so "12-08 Today" never truncates`);
    assert.ok(dailyDateW >= 3.1, `.sw-daily-date (${dailyDateW}em) must be >= 3.1em so "12-08" never collapses to "12-..."`);
    assert.ok(
        extSrc.includes('dateLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE') &&
        extSrc.includes('weekdayLbl.clutter_text.ellipsize = Pango.EllipsizeMode.NONE'),
        'daily date & weekday labels must disable Pango ellipsize'
    );
    assert.ok(
        cssSrc.includes('.sw-hourly-prob {\n  min-height: 1.35em;') &&
        extSrc.includes("text: probVal >= 10 ? `${probVal}%` : '\\u00A0'"),
        'hourly prob row must reserve constant height so slots without precip% stay vertically aligned'
    );
}

// 9i. Saved Locations quick switcher & Zero-resident Weather Alerts contracts
{
    assert.ok(
        extSrc.includes('_locStrip') &&
        extSrc.includes('_renderSavedLocations') &&
        extSrc.includes('_triggerSelectLocation') &&
        extSrc.includes("'locations', 'select'"),
        'extension.js must wire saved-location switcher chips and locations select'
    );
    assert.ok(
        prefsSrc.includes("'locations', 'save-current'") &&
        prefsSrc.includes("'locations', 'add'") &&
        prefsSrc.includes("'locations', 'remove'") &&
        prefsSrc.includes("'check-alerts', '--send', '--force-test'") &&
        prefsSrc.includes("'--alerts'") &&
        prefsSrc.includes("'--alert-cooldown'"),
        'prefs.js must wire Saved Locations management and Weather Shift Alerts controls'
    );
    for (const cssFile of ['stylesheet.css', 'stylesheet-dark.css', 'stylesheet-light.css']) {
        const sheet = fs.readFileSync(path.join(EXT_DIR, cssFile), 'utf8');
        for (const cls of [
            '.sw-loc-strip',
            '.sw-loc-chip',
            '.sw-loc-chip-active',
            '.sw-motion-off .sw-loc-chip',
            '.sw-warning-banner',
            '.sw-warning-red',
            '.sw-warning-orange',
            '.sw-warning-yellow',
            '.sw-warning-blue',
            '.sw-warning-gray',
            '.sw-motion-off .sw-warning-banner',
        ]) {
            assert.ok(sheet.includes(cls), `${cssFile} missing ${cls}`);
        }
    }

    assert.equal(formatOfficialWarningBanner([], 'zh'), null);
    assert.equal(formatOfficialWarningBanner(null, 'en'), null);
    const b = formatOfficialWarningBanner([
        {
            id: '110100_1',
            headline: '北京市气象台发布大风橙色预警信号',
            event: '大风橙色预警信号',
            severity: 'severe',
            level_color: 'orange',
            sender: '北京市气象台',
            issued_at: '2026/12/07 11:30',
            description: '预计未来12小时将出现9级阵风。',
            source: 'NMC China',
        },
        {
            id: '110100_2',
            headline: '雷雨大风黄色预警信号',
            event: '雷雨大风黄色预警信号',
            severity: 'moderate',
            level_color: 'yellow',
        },
    ], 'zh');
    assert.equal(b.color, 'orange');
    assert.equal(b.badge, '橙色预警');
    assert.equal(b.extraCount, 1);
    assert.equal(b.meta, '北京市气象台 · 12-07 11:30 · NMC China');
    assert.ok(b.detail.includes('9级阵风') && b.detail.includes('雷雨大风黄色预警信号'));

    assert.equal(formatWarningIssuedAt('2026-12-07T15:30+08:00'), '12-07 15:30');
    assert.equal(formatWarningIssuedAt('2026-12-06T11:11:00-08:00'), '12-06 11:11');
    assert.equal(formatWarningIssuedAt('2026/12/07 11:28'), '12-07 11:28');
    assert.equal(formatWarningIssuedAt(''), '');
    assert.equal(formatProviderLabel('Open-Meteo (Quota Guard)', 'zh'), 'Open-Meteo · 配额保护');
    assert.equal(formatProviderLabel('Open-Meteo (Quota Guard)', 'en'), 'Open-Meteo · Quota Guard');
    assert.ok(prefsSrc.includes("'--qweather-monthly-limit'"), 'prefs.js must wire --qweather-monthly-limit');

    const bEn = formatOfficialWarningBanner([{id: 'w1', event: 'High Wind', level_color: 'red'}], 'en');
    assert.equal(bEn.badge, 'Red Alert');

    const baseSnap = {
        fetched_at_unix: 1700000000,
        observed_at: '2026-12-07T11:30',
        city: '北京',
        current: {temp_c: 12, icon_name: 'weather-overcast-symbolic', uv_index: 1, pressure_hpa: 1015},
        official_warnings: [],
    };
    const k0 = computeRenderKey(baseSnap, {}, 1);
    const k1 = computeRenderKey({...baseSnap, official_warnings: [{id: 'w1', level_color: 'blue'}]}, {}, 1);
    assert.notEqual(k0, k1, 'computeRenderKey must invalidate when official_warnings change');

    assert.ok(
        extSrc.includes('io.github.simpleweatherrs.Extension') &&
        extSrc.includes('MessageTray.Notification') &&
        extSrc.includes('_unexportNotificationService') &&
        extSrc.includes('notification.connect(\'activated\''),
        'extension.js must expose clickable MessageTray notifications with clean disable() unexport'
    );
}

console.log(`JS unit & contract checks OK (${schemaKeys.size} schema keys, ${iconNames.size} icons, ${weatherIcons.length} custom SVGs verified)`);
