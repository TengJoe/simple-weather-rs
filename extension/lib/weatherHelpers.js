/*
 * Pure, dependency-free formatting & layout helpers shared by
 * GNOME Shell extension, Libadwaita prefs, and automated unit tests.
 */

export function resolveLanguage(pref = 'auto', localeHint = '') {
    if (pref === 'zh' || pref === 'en')
        return pref;
    const tokens = String(localeHint ?? '')
        .toLowerCase()
        .split(/[,:]+/)
        .map(s => s.trim())
        .filter(Boolean);
    for (const tok of tokens) {
        if (tok === 'zh' || tok.startsWith('zh_') || tok.startsWith('zh-'))
            return 'zh';
        if (tok === 'en' || tok.startsWith('en_') || tok.startsWith('en-'))
            return 'en';
    }
    return 'en';
}

const UI_STRINGS = {
    zh: {
        appName: '简约天气',
        metricsTitle: '实况指标',
        hourlyTitle: '逐小时趋势',
        dailyTitle: '未来预报',
        tempRangePrefix: '温度',
        feelsLike: '体感',
        pressure: '气压',
        preparing: '准备中…',
        refreshing: '更新中…',
        locating: '定位中…',
        switching: '切换中…',
        staleSuffix: '缓存偏旧',
        netErrSuffix: '网络异常 · 显示缓存',
        launchErrSuffix: '启动失败 · 显示缓存',
        missingBinSuffix: '未找到 weatherctl · 需安装后端',
        missingBinHelp: '未找到 weatherctl 后端程序。请运行安装脚本或参见项目 README：\nhttps://github.com/TengJoe/simple-weather-rs',
        a11yRefresh: '刷新天气数据',
        a11yLocate: '自动定位',
        a11yPrefs: '天气设置',
        a11ySwitchCity: '切换收藏城市',
        previewClockSample: '12月3日 星期四 21:30',
        defaultCity: '北京',
    },
    en: {
        appName: 'SimpleWeather RS',
        metricsTitle: 'Live Metrics',
        hourlyTitle: 'Hourly Trend',
        dailyTitle: 'Forecast',
        tempRangePrefix: 'H/L',
        feelsLike: 'Feels',
        pressure: 'Pressure',
        preparing: 'Preparing…',
        refreshing: 'Updating…',
        locating: 'Locating…',
        switching: 'Switching…',
        staleSuffix: 'Stale cache',
        netErrSuffix: 'Network error · Cached',
        launchErrSuffix: 'Launch failed · Cached',
        missingBinSuffix: 'weatherctl not found · backend required',
        missingBinHelp: 'The weatherctl backend was not found. Run the installer or see the project README:\nhttps://github.com/TengJoe/simple-weather-rs',
        a11yRefresh: 'Refresh weather',
        a11yLocate: 'Auto locate',
        a11yPrefs: 'Weather settings',
        a11ySwitchCity: 'Switch saved city',
        previewClockSample: 'Thu Dec 3, 21:30',
        defaultCity: 'Beijing',
    },
};

export function getUiStrings(lang = 'zh') {
    return UI_STRINGS[lang === 'en' ? 'en' : 'zh'];
}

const COMMON_CITY_PAIRS = [
    ['纽约', 'New York', ['纽约市', '紐約', '紐約市']],
    ['长沙', 'Changsha', ['长沙市', '長沙', '長沙市']],
    ['北京', 'Beijing', ['北京市']],
    ['上海', 'Shanghai', ['上海市']],
    ['广州', 'Guangzhou', ['广州市', '廣州', '廣州市']],
    ['深圳', 'Shenzhen', ['深圳市']],
    ['成都', 'Chengdu', ['成都市']],
    ['杭州', 'Hangzhou', ['杭州市']],
    ['武汉', 'Wuhan', ['武汉市', '武漢', '武漢市']],
    ['南京', 'Nanjing', ['南京市']],
    ['西安', 'Xi\'an', ['西安市']],
    ['重庆', 'Chongqing', ['重庆市', '重慶', '重慶市']],
    ['苏州', 'Suzhou', ['苏州市', '蘇州', '蘇州市']],
    ['天津', 'Tianjin', ['天津市']],
    ['香港', 'Hong Kong', ['香港特別行政區', '香港特别行政区']],
    ['澳门', 'Macau', ['澳門', '澳门特别行政区', '澳門特別行政區']],
    ['台北', 'Taipei', ['台北市', '臺北', '臺北市']],
    ['东京', 'Tokyo', ['東京', '东京都', '東京都']],
    ['首尔', 'Seoul', ['首爾', '首尔特别市', '首爾特別市']],
    ['新加坡', 'Singapore', []],
    ['伦敦', 'London', ['倫敦']],
    ['巴黎', 'Paris', []],
    ['柏林', 'Berlin', []],
    ['悉尼', 'Sydney', ['雪梨']],
    ['洛杉矶', 'Los Angeles', ['洛杉磯', '洛杉矶市']],
    ['旧金山', 'San Francisco', ['舊金山', '三藩市']],
    ['西雅图', 'Seattle', ['西雅圖']],
    ['芝加哥', 'Chicago', ['芝加哥市']],
    ['波士顿', 'Boston', ['波士頓']],
    ['华盛顿', 'Washington', ['華盛頓', '华盛顿特区', '華盛頓特區']],
    ['多伦多', 'Toronto', ['多倫多']],
    ['温哥华', 'Vancouver', ['溫哥華']],
];

const CITY_ZH_TO_EN = new Map();
const CITY_EN_TO_ZH = new Map();
for (const [zh, en, aliases] of COMMON_CITY_PAIRS) {
    CITY_ZH_TO_EN.set(zh, en);
    for (const a of aliases)
        CITY_ZH_TO_EN.set(a, en);
    CITY_EN_TO_ZH.set(en.toLowerCase(), zh);
}

/**
 * Resolve localized display city name from snapshot/config bilingual fields
 * (`city_zh`, `city_en`) with a built-in dictionary fallback for common cities.
 */
export function formatCityName(snapOrCity, lang = 'zh') {
    const isObj = snapOrCity !== null && typeof snapOrCity === 'object';
    const raw = (isObj ? snapOrCity.city : snapOrCity) ?? '';
    const trimmed = String(raw).trim();
    if (lang === 'en') {
        const explicitEn = isObj && typeof snapOrCity.city_en === 'string' ? snapOrCity.city_en.trim() : '';
        if (explicitEn)
            return explicitEn;
        return CITY_ZH_TO_EN.get(trimmed) ?? trimmed;
    }
    const explicitZh = isObj && typeof snapOrCity.city_zh === 'string' ? snapOrCity.city_zh.trim() : '';
    if (explicitZh)
        return explicitZh;
    return CITY_EN_TO_ZH.get(trimmed.toLowerCase()) ?? trimmed;
}

export function formatProviderLabel(providerLabel, lang = 'zh') {
    const raw = providerLabel || 'Open-Meteo';
    if (raw === 'Open-Meteo (Quota Guard)')
        return lang === 'en' ? 'Open-Meteo · Quota Guard' : 'Open-Meteo · 配额保护';
    if (lang === 'en')
        return raw === '和风天气' ? 'QWeather' : raw;
    return raw === 'QWeather' ? '和风天气' : raw;
}

const WMO_TEXT = Object.assign(Object.create(null), {
    0: ['晴', 'Clear'],
    1: ['晴间少云', 'Mostly Clear'],
    2: ['多云', 'Partly Cloudy'],
    3: ['阴', 'Overcast'],
    45: ['雾', 'Fog'],
    48: ['雾', 'Fog'],
    51: ['毛毛雨', 'Drizzle'],
    53: ['毛毛雨', 'Drizzle'],
    55: ['毛毛雨', 'Drizzle'],
    56: ['冻雨', 'Freezing Rain'],
    57: ['冻雨', 'Freezing Rain'],
    61: ['小雨', 'Light Rain'],
    63: ['中雨', 'Rain'],
    65: ['大雨', 'Heavy Rain'],
    66: ['冻雨', 'Freezing Rain'],
    67: ['冻雨', 'Freezing Rain'],
    71: ['雪', 'Snow'],
    73: ['雪', 'Snow'],
    75: ['雪', 'Snow'],
    77: ['雪', 'Snow'],
    80: ['小雨', 'Light Rain'],
    81: ['中雨', 'Rain'],
    82: ['大雨', 'Heavy Rain'],
    85: ['雪', 'Snow'],
    86: ['雪', 'Snow'],
    95: ['雷阵雨', 'T-Storm'],
    96: ['冰雹雷暴', 'Hail Storm'],
    99: ['冰雹雷暴', 'Hail Storm'],
});

const COND_ZH_TO_EN = Object.assign(Object.create(null), {
    '晴': 'Clear',
    '晴间少云': 'Mostly Clear',
    '多云': 'Partly Cloudy',
    '阴': 'Overcast',
    '雾': 'Fog',
    '雾霾': 'Haze',
    '毛毛雨': 'Drizzle',
    '冻雨': 'Freezing Rain',
    '阵雨': 'Showers',
    '小雨': 'Light Rain',
    '中雨': 'Rain',
    '大雨': 'Heavy Rain',
    '雨': 'Rain',
    '雪': 'Snow',
    '雷阵雨': 'T-Storm',
    '冰雹雷暴': 'Hail Storm',
});

const COND_EN_TO_ZH = Object.assign(Object.create(null), {
    clear: '晴',
    sunny: '晴',
    'mostly clear': '晴间少云',
    'partly cloudy': '多云',
    cloudy: '多云',
    overcast: '阴',
    fog: '雾',
    mist: '雾',
    haze: '雾霾',
    drizzle: '毛毛雨',
    'freezing rain': '冻雨',
    showers: '阵雨',
    'shower rain': '阵雨',
    'light rain': '小雨',
    rain: '中雨',
    'heavy rain': '大雨',
    snow: '雪',
    'light snow': '雪',
    thundershower: '雷阵雨',
    't-storm': '雷阵雨',
    thunderstorm: '雷阵雨',
    'hail storm': '冰雹雷暴',
});

const ICON_FALLBACK_TEXT = Object.assign(Object.create(null), {
    'weather-clear-symbolic': ['晴', 'Clear'],
    'weather-clear-night-symbolic': ['晴', 'Clear'],
    'weather-few-clouds-symbolic': ['多云', 'Partly Cloudy'],
    'weather-few-clouds-night-symbolic': ['多云', 'Partly Cloudy'],
    'weather-overcast-symbolic': ['阴', 'Overcast'],
    'weather-fog-symbolic': ['雾', 'Fog'],
    'weather-showers-scattered-symbolic': ['小雨', 'Light Rain'],
    'weather-showers-symbolic': ['中雨', 'Rain'],
    'weather-snow-symbolic': ['雪', 'Snow'],
    'weather-storm-symbolic': ['雷阵雨', 'T-Storm'],
});

export function translateCondition(conditionText, weatherCode = null, iconName = '', lang = 'zh') {
    const idx = lang === 'en' ? 1 : 0;
    const raw = typeof conditionText === 'string' ? conditionText.trim() : '';
    if (lang === 'en') {
        if (raw && COND_ZH_TO_EN[raw])
            return COND_ZH_TO_EN[raw];
        if (Number.isFinite(weatherCode) && WMO_TEXT[weatherCode])
            return WMO_TEXT[weatherCode][1];
        if (raw && !/[\u4e00-\u9fff]/.test(raw))
            return raw;
        return ICON_FALLBACK_TEXT[iconName]?.[1] ?? (raw || 'Cloudy');
    }
    if (raw && COND_EN_TO_ZH[raw.toLowerCase()])
        return COND_EN_TO_ZH[raw.toLowerCase()];
    if (raw && /[\u4e00-\u9fff]/.test(raw))
        return raw;
    if (Number.isFinite(weatherCode) && WMO_TEXT[weatherCode])
        return WMO_TEXT[weatherCode][0];
    return ICON_FALLBACK_TEXT[iconName]?.[idx] ?? (raw || '多云');
}

export function windCompass(deg, lang = 'zh') {
    if (typeof deg !== 'number' || !Number.isFinite(deg))
        return '';
    const dirs = lang === 'en'
        ? ['N', 'NE', 'E', 'SE', 'S', 'SW', 'W', 'NW']
        : ['北', '东北', '东', '东南', '南', '西南', '西', '西北'];
    const idx = Math.round((((deg % 360) + 360) % 360) / 45) % 8;
    return dirs[idx];
}

export function formatTemp(tempC, unit = 'c') {
    if (typeof tempC !== 'number' || !Number.isFinite(tempC))
        return '--°';
    if (unit === 'f')
        return `${Math.round(tempC * 9 / 5 + 32)}°`;
    return `${Math.round(tempC)}°`;
}

export function formatWind(kmh, unit = 'kmh') {
    if (typeof kmh !== 'number' || !Number.isFinite(kmh))
        return '--';
    const safe = Math.max(0, kmh);
    if (unit === 'ms')
        return `${(safe / 3.6).toFixed(1)} m/s`;
    return `${Math.round(safe)} km/h`;
}

/**
 * Format a forecast row label as "MM-DD 周X" (zh) or "MM-DD Day" (en).
 *
 * Every row uses the same shape, including today and tomorrow, so date and
 * weekday columns align smoothly across all forecast rows.
 *
 * @param {string} dateStr - ISO date, e.g. "2026-12-08"
 * @param {number} index - 0 = today, 1 = tomorrow
 * @param {string} [lang='zh'] - 'zh' or 'en'
 * @returns {string}
 */
export function formatDayLabel(dateStr, index, lang = 'zh') {
    const raw = typeof dateStr === 'string' ? dateStr.trim() : String(dateStr ?? '');
    const isoDay = raw.length >= 10 ? raw.slice(0, 10) : raw;
    const md = isoDay.length >= 10 ? isoDay.slice(5, 10) : isoDay;
    const d = new Date(`${isoDay}T00:00:00`);
    const weekdays = lang === 'en'
        ? ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']
        : ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
    const wd = Number.isNaN(d.getTime()) ? '' : (weekdays[d.getDay()] ?? '');

    const todayLbl = lang === 'en' ? 'Today' : '今天';
    const tmwLbl = lang === 'en' ? 'Tmw' : '明天';
    const suffix = index === 0
        ? todayLbl
        : (index === 1 ? tmwLbl : wd);
    return suffix ? `${md} ${suffix}` : md;
}

export function pickHourlySlots(hourly, count = 6) {
    if (!Array.isArray(hourly) || hourly.length === 0)
        return [];
    const target = Math.max(4, Math.min(8, count || 6));
    const step = hourly.length >= target * 3 ? 3 : (hourly.length >= target * 2 ? 2 : 1);
    const picked = [];
    for (let i = 0; i < hourly.length && picked.length < target; i += step)
        picked.push(hourly[i]);
    return picked;
}

export function iconColorClass(iconName) {
    if (!iconName)
        return 'sw-ico-cloud';
    if (iconName.includes('clear-night'))
        return 'sw-ico-night';
    if (iconName.includes('clear'))
        return 'sw-ico-sun';
    if (iconName.includes('storm'))
        return 'sw-ico-storm';
    if (iconName.includes('snow'))
        return 'sw-ico-snow';
    if (iconName.includes('showers'))
        return 'sw-ico-rain';
    if (iconName.includes('fog'))
        return 'sw-ico-fog';
    if (iconName.includes('few-clouds-night'))
        return 'sw-ico-night';
    if (iconName.includes('few-clouds'))
        return 'sw-ico-partly';
    return 'sw-ico-cloud';
}

/**
 * Computes balanced rows on a 6-unit virtual grid inside a single unified frame.
 * Row sizes partition N using 3s and 2s so no row has a lone 1-item orphan (for N >= 2).
 */
export function computeBentoLayout(count) {
    if (count <= 0)
        return [];
    if (count === 1)
        return [{col: 0, row: 0, colSpan: 6, isWideTail: true}];

    const rowSizes = [];
    let rem = count;
    while (rem > 0) {
        if (rem === 4) {
            rowSizes.push(2, 2);
            break;
        }
        if (rem === 2) {
            rowSizes.push(2);
            break;
        }
        rowSizes.push(3);
        rem -= 3;
    }

    const placements = [];
    rowSizes.forEach((itemsInRow, rowIdx) => {
        const span = 6 / itemsInRow;
        for (let c = 0; c < itemsInRow; c++) {
            placements.push({
                col: c * span,
                row: rowIdx,
                colSpan: span,
                isWideTail: false,
            });
        }
    });
    return placements;
}

export function formatPillParts({city, tempC, conditionText, tempUnit, showIcon, showTemp, showCond, showCity}) {
    let effectiveTemp = Boolean(showTemp);
    if (!showIcon && !effectiveTemp && !showCond && !showCity)
        effectiveTemp = true;
    return {
        showCity: Boolean(showCity && city),
        cityText: city ?? '',
        showIcon: Boolean(showIcon),
        showTemp: effectiveTemp,
        tempText: formatTemp(tempC, tempUnit),
        showCond: Boolean(showCond && conditionText),
        condText: conditionText ?? '',
    };
}

/**
 * Maps Celsius temperature to Apple Weather-style thermal zone palette stops.
 */
export function tempZoneColor(tempC) {
    if (tempC <= 0)
        return '#5bc0eb';
    if (tempC <= 10)
        return '#62a0ea';
    if (tempC <= 18)
        return '#57e389';
    if (tempC <= 25)
        return '#f6d32d';
    if (tempC <= 31)
        return '#ff7800';
    return '#e01b24';
}

/**
 * Computes geometry, thermal gradient colors, and today's live temperature marker dot
 * along the multi-day shared temperature track.
 */
export function computeTempRangeBar({
    dayMinC,
    dayMaxC,
    weekMinC,
    weekMaxC,
    trackWidth = 84,
    dotSize = 8,
    currentTempC = null,
    isToday = false,
}) {
    const safeTrack = Number.isFinite(trackWidth) && trackWidth > 0 ? trackWidth : 84;
    const minBarWidth = Math.min(safeTrack, Math.max(8, isToday ? dotSize : 8));
    if (![dayMinC, dayMaxC, weekMinC, weekMaxC].every(v => typeof v === 'number' && Number.isFinite(v))) {
        return {
            leftPx: 0,
            barWidthPx: minBarWidth,
            startColor: tempZoneColor(15),
            endColor: tempZoneColor(15),
            dotLeftPx: null,
        };
    }
    const span = Math.max(1, weekMaxC - weekMinC);
    const rawLeft = Math.round(((dayMinC - weekMinC) / span) * safeTrack);
    const leftPx = Math.max(0, Math.min(safeTrack - minBarWidth, rawLeft));
    const rawWidth = Math.round(((dayMaxC - dayMinC) / span) * safeTrack);
    const barWidthPx = Math.max(minBarWidth, Math.min(safeTrack - leftPx, rawWidth));

    let dotLeftPx = null;
    if (isToday && typeof currentTempC === 'number' && Number.isFinite(currentTempC)) {
        const ratio = Math.max(0, Math.min(1, (currentTempC - weekMinC) / span));
        const rawDotLeft = Math.round(ratio * safeTrack - dotSize / 2);
        const maxDotLeft = Math.max(leftPx, leftPx + barWidthPx - dotSize);
        dotLeftPx = Math.max(leftPx, Math.min(maxDotLeft, rawDotLeft));
    }

    return {
        leftPx,
        barWidthPx,
        startColor: tempZoneColor(dayMinC),
        endColor: tempZoneColor(dayMaxC),
        dotLeftPx,
    };
}

/**
 * Computes balanced column assignment & narrow collapse mode for any active combination
 * of ['hero', 'metrics', 'hourly', 'daily'] so sparse configs never leave empty voids
 * and wide 8-slot/7-day cards (hourly, daily) never get crushed inside the narrow left column.
 */
export function computePopoverPlan({hasHero, metricCount, hasHourly, hasDaily}) {
    const hasMetrics = metricCount > 0;
    const active = [];
    if (hasHero) active.push('hero');
    if (hasMetrics) active.push('metrics');
    if (hasHourly) active.push('hourly');
    if (hasDaily) active.push('daily');

    const stackNarrow = keys => keys.map((key, idx) => ({
        key,
        col: 0,
        row: idx,
        colSpan: 1,
        rowSpan: 1,
    }));

    if (active.length === 0)
        return {isNarrow: true, left: [], right: [], placements: []};

    // <= 2 visible cards always stack crisply in single-column mode with zero gaps.
    if (active.length <= 2)
        return {isNarrow: true, left: active, right: [], placements: stackNarrow(active)};

    if (active.length === 3) {
        if (!hasMetrics) {
            const left = ['hero', 'hourly', 'daily'];
            return {isNarrow: true, left, right: [], placements: stackNarrow(left)};
        }
        if (!hasDaily) {
            const left = ['hero', 'hourly', 'metrics'];
            return {isNarrow: true, left, right: [], placements: stackNarrow(left)};
        }
        if (!hasHourly) {
            return {
                isNarrow: false,
                left: ['hero', 'metrics'],
                right: ['daily'],
                placements: [
                    {key: 'hero', col: 0, row: 0, colSpan: 1, rowSpan: 1},
                    {key: 'metrics', col: 0, row: 1, colSpan: 1, rowSpan: 1},
                    {key: 'daily', col: 1, row: 0, colSpan: 1, rowSpan: 2},
                ],
            };
        }
        return {
            isNarrow: false,
            left: ['metrics'],
            right: ['hourly', 'daily'],
            placements: [
                {key: 'metrics', col: 0, row: 0, colSpan: 1, rowSpan: 2},
                {key: 'hourly', col: 1, row: 0, colSpan: 1, rowSpan: 1},
                {key: 'daily', col: 1, row: 1, colSpan: 1, rowSpan: 1},
            ],
        };
    }

    // All 4 cards active: strict 2x2 cross-aligned grid (Hero|Hourly on row 0, Metrics|Daily on row 1).
    return {
        isNarrow: false,
        left: ['hero', 'metrics'],
        right: ['hourly', 'daily'],
        placements: [
            {key: 'hero', col: 0, row: 0, colSpan: 1, rowSpan: 1},
            {key: 'hourly', col: 1, row: 0, colSpan: 1, rowSpan: 1},
            {key: 'metrics', col: 0, row: 1, colSpan: 1, rowSpan: 1},
            {key: 'daily', col: 1, row: 1, colSpan: 1, rowSpan: 1},
        ],
    };
}

/**
 * Formats sea-level pressure context hint cleanly.
 */
export function formatPressureLabel(pressureHpa, lang = 'zh') {
    if (!Number.isFinite(pressureHpa))
        return lang === 'en' ? 'Steady' : '气压平稳';
    if (pressureHpa >= 1020)
        return lang === 'en' ? 'High · Fair' : '高气压 · 晴稳';
    if (pressureHpa < 1005)
        return lang === 'en' ? 'Low · Unsettled' : '低气压 · 易阴雨';
    return lang === 'en' ? 'Steady' : '气压平稳';
}

/**
 * Formats daylight duration between 'HH:MM' sunrise and sunset strings.
 */
export function formatDaylightDuration(sunrise, sunset, lang = 'zh') {
    if (typeof sunrise !== 'string' || typeof sunset !== 'string')
        return '';
    const parseMins = s => {
        const parts = s.split(':');
        if (parts.length !== 2)
            return NaN;
        const h = Number(parts[0]);
        const m = Number(parts[1]);
        if (!Number.isInteger(h) || !Number.isInteger(m) || h < 0 || h >= 24 || m < 0 || m >= 60)
            return NaN;
        return h * 60 + m;
    };
    const start = parseMins(sunrise);
    const end = parseMins(sunset);
    if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start)
        return '';
    const diff = end - start;
    const h = Math.floor(diff / 60);
    const m = diff % 60;
    return lang === 'en'
        ? `Daylight ${h}h ${String(m).padStart(2, '0')}m`
        : `昼长 ${h}时${String(m).padStart(2, '0')}分`;
}

/**
 * Formats provider + local sync timestamp (plus provider 15-min observation slot when distinct)
 * so manual refreshes visibly reflect real-time sync immediately.
 */
export function formatSyncLabel(opts = {}) {
    const {
        providerLabel = '',
        observedAt = '',
        fetchedAtUnix = null,
        includeSeconds = false,
        lang = 'zh',
    } = opts ?? {};
    const prov = formatProviderLabel(providerLabel, lang);
    const obsHhmm = typeof observedAt === 'string' && observedAt.includes('T')
        ? observedAt.split('T')[1].slice(0, 5)
        : '';

    let syncStr = '';
    if (Number.isFinite(fetchedAtUnix) && fetchedAtUnix > 0) {
        const d = new Date(fetchedAtUnix * 1000);
        const hh = String(d.getHours()).padStart(2, '0');
        const mm = String(d.getMinutes()).padStart(2, '0');
        const ss = String(d.getSeconds()).padStart(2, '0');
        syncStr = includeSeconds ? `${hh}:${mm}:${ss}` : `${hh}:${mm}`;
    }

    const syncVerb = lang === 'en' ? 'Synced' : '同步';
    const obsTag = lang === 'en' ? 'Obs' : '站报';
    if (syncStr && obsHhmm) {
        const syncHm = syncStr.slice(0, 5);
        return syncHm === obsHhmm
            ? `${prov} · ${syncVerb} ${syncStr}`
            : `${prov} · ${syncVerb} ${syncStr} (${obsTag} ${obsHhmm})`;
    }
    if (syncStr)
        return `${prov} · ${syncVerb} ${syncStr}`;
    if (obsHhmm)
        return `${prov} · ${obsHhmm}`;
    return prov;
}

/**
 * Compute the polyline points for the hourly temperature sparkline.
 *
 * The line spans the slot centres so each point sits directly under its
 * slot's temperature label. Returns null when there is nothing to draw
 * (fewer than two finite samples), which lets the caller skip the widget
 * instead of drawing a degenerate line.
 *
 * @param {Array<{temp_c: number}>} slots - the picked hourly slots
 * @param {number} width  - drawable width in px
 * @param {number} height - drawable height in px
 * @param {number} [padY=4] - vertical inset so the stroke is never clipped
 * @returns {{points: Array<{x: number, y: number}>, min: number, max: number}|null}
 */
export function computeSparkline(slots) {
    if (!Array.isArray(slots) || slots.length < 2)
        return null;
    const temps = slots.map(s => Number(s?.temp_c));
    if (temps.some(t => !Number.isFinite(t)))
        return null;
    return {
        temps,
        min: Math.min(...temps),
        max: Math.max(...temps),
    };
}

/**
 * Turn sparkline data into drawable points for a concrete canvas size.
 *
 * This is deliberately separate from computeSparkline(): the widget's width
 * is only known inside the repaint handler via get_surface_size(), and using
 * a width measured earlier produced a line that covered just 68% of the
 * slots. Layout must always follow the surface being painted.
 *
 * Points sit on the CENTRE of each slot: the hourly grid is n equal columns
 * separated by `gap` px, so slot i spans [i*(slotW+gap), i*(slotW+gap)+slotW]
 * and its centre is i*(slotW+gap) + slotW/2.
 */
export function layoutSparkline(data, width, height, padY = 4, gap = 0) {
    if (!data || !Array.isArray(data.temps) || data.temps.length < 2)
        return null;
    if (!(width > 0) || !(height > 0))
        return null;

    const {temps, min, max} = data;
    const n = temps.length;
    const span = max - min || 1;
    const usableH = Math.max(1, height - padY * 2);
    const slotW = Math.max(1, (width - gap * (n - 1)) / n);
    const stepX = slotW + gap;

    const points = temps.map((t, i) => ({
        x: i * stepX + slotW / 2,
        y: max === min
            ? padY + usableH / 2
            : padY + (1 - (t - min) / span) * usableH,
    }));
    return {points, min, max};
}

/**
 * Compute a weather-driven vertical sky gradient for the hero card.
 *
 * Driven by the CONTINUOUS fields the backend already provides (cloud cover,
 * precipitation, visibility, UV, temperature, night flag, and raw WMO code).
 *
 * Uses St's safe `vertical` gradient (`direction: 'vertical'`, `start`, `end`)
 * and deliberately never emits an angle string (angled gradients crash
 * GNOME Shell's `_st_theme_node_ensure_background`).
 */
export function computeHeroBackdrop(cur) {
    const clamp01 = v => Math.min(1, Math.max(0, v));
    const num = (v, d) => (Number.isFinite(v) ? v : d);
    const mix = (a, b, t) => [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ];

    const isNight = !!cur?.is_night;
    const tempC = num(cur?.temp_c, 20);
    const cloud = clamp01(num(cur?.cloud_cover_percent, 0) / 100);
    const precipMm = Math.max(0, num(cur?.precipitation_mm, 0));
    const precipProb = clamp01(num(cur?.precip_prob_percent, 0) / 100);
    const uv = Math.max(0, num(cur?.uv_index, 0));
    const visKm = num(cur?.visibility_km, 20);

    const code = Number.isFinite(cur?.weather_code) ? cur.weather_code : null;

    let codeWet = null;
    if (code !== null) {
        if (code >= 95)
            codeWet = 0.90;
        else if (code >= 80 && code <= 82)
            codeWet = 0.55 + (code - 80) * 0.13;
        else if (code >= 61 && code <= 65)
            codeWet = 0.45 + (code - 61) * 0.14;
        else if (code >= 51 && code <= 55)
            codeWet = 0.26 + (code - 51) * 0.09;
        else if (code >= 71 && code <= 77)
            codeWet = 0.42;
        else if (code >= 85 && code <= 86)
            codeWet = 0.50;
        else if (code === 45 || code === 48)
            codeWet = 0.30;
    }
    const freezing = code === 56 || code === 57 || code === 66 || code === 67;
    const hail = code === 96 || code === 99;

    const wet = clamp01(Math.max((precipMm - 0.1) / 8, precipProb * 0.55, codeWet ?? 0));
    const fog = clamp01((5 - visKm) / 4);
    const snowy = wet > 0.15 && tempC <= 1.5
        ? clamp01((1.5 - tempC) / 4)
        : 0;

    const CLEAR_DAY = [82, 148, 228];
    const OVERCAST  = [124, 134, 150];
    const NIGHT_SKY = [44, 58, 118];
    const RAIN_SKY  = [58, 94, 144];
    const SNOW_SKY  = [186, 212, 238];
    const FOG_SKY   = [156, 166, 180];

    let base = mix(CLEAR_DAY, OVERCAST, cloud);
    if (isNight)
        base = mix(base, NIGHT_SKY, 0.78);
    base = mix(base, RAIN_SKY, wet * 0.72);
    base = mix(base, SNOW_SKY, snowy * 0.80);
    base = mix(base, FOG_SKY, fog * 0.85);
    if (freezing)
        base = mix(base, [142, 190, 228], 0.55);
    if (hail)
        base = mix(base, [54, 60, 92], 0.45);

    const clarity = 1 - Math.max(cloud, wet, fog);
    const uvBoost = clamp01(uv / 8) * 0.16;
    let strength = 0.14 + clarity * 0.14 + uvBoost;
    if (isNight)
        strength *= 0.84;
    strength = Math.min(0.30, Math.max(0.14, strength));

    const warmth = clamp01(tempC / 32);
    const WARM = [255, 186, 74];
    const COOL = [106, 182, 236];
    const tint = mix(COOL, WARM, warmth);
    const k = clarity * warmth * (isNight ? 0.05 : 0.24);
    const kCool = clarity * (1 - warmth) * (isNight ? 0.05 : 0.24);
    const tr = mix(base, tint, k);
    const cr2 = mix(tr, COOL, kCool);
    const r = Math.round(Math.min(255, Math.max(0, cr2[0])));
    const g = Math.round(Math.min(255, Math.max(0, cr2[1])));
    const b = Math.round(Math.min(255, Math.max(0, cr2[2])));

    // Cap topAlpha at 0.40 so WCAG AA (>= 4.5:1) holds for subtext across all
    // extreme weather conditions (including +52°C high-UV clear sky) in both Dark & Light modes.
    const topAlpha = Math.min(0.40, Math.max(0.16, strength + 0.10));
    const botR = Math.round(r * 0.55);
    const botG = Math.round(g * 0.55);
    const botB = Math.round(b * 0.58);
    const botAlpha = Math.min(0.30, Math.max(0.08, topAlpha * 0.52));

    const start = `rgba(${r}, ${g}, ${b}, ${topAlpha.toFixed(3)})`;
    const end = `rgba(${botR}, ${botG}, ${botB}, ${botAlpha.toFixed(3)})`;
    return {
        direction: 'vertical',
        start,
        end,
        color: start,
        accent: `rgba(${Math.min(255, r + 40)}, ${Math.min(255, g + 40)}, ${Math.min(255, b + 40)}, 0.95)`,
    };
}

/**
 * Continuous version of tempZoneColor for the hourly sparkline.
 *
 * tempZoneColor() steps between six fixed colours at hard thresholds, so a
 * line drawn with it shows visible colour bands wherever a segment crosses
 * 10/18/25/31°C. This blends linearly between the same stops instead, which
 * keeps the familiar thermal palette while letting the line change smoothly.
 *
 * Stops sit at the midpoint of each tempZoneColor band, so the two agree at
 * the centre of every band and differ only in how they transition.
 *
 * @param {number} tempC
 * @returns {string} `#rrggbb`
 */
export function tempZoneColorSmooth(tempC) {
    const stops = [
        [-4, [0x5b, 0xc0, 0xeb]],
        [5, [0x62, 0xa0, 0xea]],
        [14, [0x57, 0xe3, 0x89]],
        [21.5, [0xf6, 0xd3, 0x2d]],
        [28, [0xff, 0x78, 0x00]],
        [36, [0xe0, 0x1b, 0x24]],
    ];
    const t = Number.isFinite(tempC) ? tempC : 14;
    if (t <= stops[0][0])
        return hex(stops[0][1]);
    const last = stops[stops.length - 1];
    if (t >= last[0])
        return hex(last[1]);

    for (let i = 0; i < stops.length - 1; i++) {
        const [t0, c0] = stops[i];
        const [t1, c1] = stops[i + 1];
        if (t >= t0 && t <= t1) {
            const k = (t - t0) / (t1 - t0);
            return hex([
                Math.round(c0[0] + (c1[0] - c0[0]) * k),
                Math.round(c0[1] + (c1[1] - c0[1]) * k),
                Math.round(c0[2] + (c1[2] - c0[2]) * k),
            ]);
        }
    }
    return hex(stops[0][1]);
}

function hex(rgb) {
    return '#' + rgb.map(v => Math.max(0, Math.min(255, v)).toString(16).padStart(2, '0')).join('');
}

/**
 * Classify a US/CN-style AQI value (0..500) into level label, colour, and 0..1 ratio.
 */
export function formatAqiInfo(aqi, lang = 'zh') {
    if (!Number.isFinite(aqi) || aqi < 0)
        return null;
    const v = Math.round(aqi);
    let level = lang === 'en' ? 'Good' : '优';
    let color = '#57e389';
    if (v > 300) {
        level = lang === 'en' ? 'Hazard' : '严重';
        color = '#c084fc';
    } else if (v > 200) {
        level = lang === 'en' ? 'Very Bad' : '重度';
        color = '#e01b24';
    } else if (v > 150) {
        level = lang === 'en' ? 'Unhealthy' : '中度';
        color = '#ff7800';
    } else if (v > 100) {
        level = lang === 'en' ? 'USG' : '轻度';
        color = '#f6d32d';
    } else if (v > 50) {
        level = lang === 'en' ? 'Moderate' : '良';
        color = '#a3e635';
    }
    return {
        value: v,
        level,
        label: `${v} · ${level}`,
        color,
        ratio: Math.min(1, Math.max(0, v / 200)),
    };
}

/**
 * Classify PM2.5 concentration (µg/m³) per WHO / GB 3095 / HJ 633 thresholds.
 */
export function formatPm25Info(pm25, lang = 'zh') {
    if (!Number.isFinite(pm25) || pm25 < 0)
        return null;
    const isEn = lang === 'en';
    let level = isEn ? 'Clean' : '优';
    let color = '#57e389';
    if (pm25 > 150) {
        level = isEn ? 'Hazard' : '严重';
        color = '#c084fc';
    } else if (pm25 > 115) {
        level = isEn ? 'Very Bad' : '重度';
        color = '#e01b24';
    } else if (pm25 > 75) {
        level = isEn ? 'Unhealthy' : '中度';
        color = '#ff7800';
    } else if (pm25 > 35) {
        level = isEn ? 'USG' : '轻度';
        color = '#f6d32d';
    } else if (pm25 > 15) {
        level = isEn ? 'Moderate' : '良';
        color = '#a3e635';
    }
    const rounded = pm25 < 10 ? pm25.toFixed(1).replace(/\.0$/, '') : String(Math.round(pm25));
    return {
        value: Number(pm25),
        level,
        label: `${rounded} µg/m³`,
        color,
        ratio: Math.min(1, Math.max(0, pm25 / 150)),
    };
}

/**
 * Deterministic fingerprint for popover render short-circuiting.
 * When unchanged across popover opens or duplicate file-monitor events,
 * updateFromSnapshot can skip tearing down and recreating ~75 St actors.
 */
export function computeRenderKey(snap, settingsState, uiScale) {
    if (!snap || !snap.current)
        return '';
    const c = snap.current;
    const aq = c.air_quality;
    const savedSig = Array.isArray(snap.saved_locations)
        ? snap.saved_locations.map(l => `${l?.city ?? ''}:${l?.city_zh ?? ''}:${l?.city_en ?? ''}`).join(',')
        : '';
    const warnSig = Array.isArray(snap.official_warnings)
        ? snap.official_warnings.map(w => `${w?.id ?? ''}:${w?.level_color ?? ''}`).join(',')
        : '';
    return [
        snap.fetched_at_unix ?? 0,
        snap.observed_at ?? '',
        snap.city ?? '',
        snap.city_zh ?? '',
        snap.city_en ?? '',
        snap.active_location_index ?? '',
        savedSig,
        warnSig,
        c.temp_c ?? '',
        c.icon_name ?? '',
        c.uv_index ?? '',
        c.pressure_hpa ?? '',
        aq?.aqi ?? '',
        aq?.pm2_5 ?? '',
        settingsState?.lang ?? 'zh',
        settingsState?.tempUnit ?? 'c',
        settingsState?.windUnit ?? 'kmh',
        settingsState?.showPanelIcon ? 1 : 0,
        settingsState?.showPanelTemp ? 1 : 0,
        settingsState?.showPanelCond ? 1 : 0,
        settingsState?.showPanelCity ? 1 : 0,
        settingsState?.showHero ? 1 : 0,
        settingsState?.showMetrics ? 1 : 0,
        settingsState?.showHourly ? 1 : 0,
        settingsState?.hourlyCount ?? 8,
        settingsState?.showDaily ? 1 : 0,
        settingsState?.dailyCount ?? 7,
        Number.isFinite(uiScale) ? uiScale.toFixed(4) : '1.0000',
    ].join('|');
}

/**
 * Returns true when cached weather data is older than maxAgeSecs (default 1 hour).
 */
export function isSnapshotStale(fetchedAtUnix, nowSecs = Math.floor(Date.now() / 1000), maxAgeSecs = 3600) {
    if (!Number.isFinite(fetchedAtUnix) || fetchedAtUnix <= 0)
        return true;
    const age = nowSecs - fetchedAtUnix;
    return age < 0 || age > maxAgeSecs;
}

/**
 * Compute monotone-clamped cubic Bezier segments through sparkline points so
 * the temperature trend draws smoothly without overshooting local extrema.
 */
export function computeSparklineCurves(points, minY = 0, maxY = Infinity) {
    if (!Array.isArray(points) || points.length < 2)
        return [];
    const clampY = y => Math.min(maxY, Math.max(minY, y));
    const segs = [];
    for (let i = 0; i < points.length - 1; i++) {
        const p0 = points[Math.max(0, i - 1)];
        const p1 = points[i];
        const p2 = points[i + 1];
        const p3 = points[Math.min(points.length - 1, i + 2)];
        const tension = 0.25;
        const cp1x = p1.x + (p2.x - p0.x) * tension;
        const cp1y = clampY(p1.y + (p2.y - p0.y) * tension);
        const cp2x = p2.x - (p3.x - p1.x) * tension;
        const cp2y = clampY(p2.y - (p3.y - p1.y) * tension);
        segs.push({from: p1, cp1: {x: cp1x, y: cp1y}, cp2: {x: cp2x, y: cp2y}, to: p2});
    }
    return segs;
}

/**
 * Produce one concise, actionable hazard/advisory line from live data ONLY when
 * an immediate condition warrants attention (active rain, strong gusts, high UV,
 * unhealthy AQI > 100, or dense fog < 3 km). Normal conditions return '' so Hero
 * never duplicates Live Metrics or Hourly Trend.
 */
export function formatWeatherAdvisory(snap, windUnit = 'kmh', lang = 'zh') {
    const cur = snap?.current;
    if (!cur)
        return '';

    if (Number.isFinite(cur.precipitation_mm) && cur.precipitation_mm >= 0.05) {
        return lang === 'en'
            ? `Rain ${cur.precipitation_mm.toFixed(1)} mm · Umbrella advised`
            : `当前降水 ${cur.precipitation_mm.toFixed(1)} mm · 出行备伞`;
    }

    if (Number.isFinite(cur.wind_gusts_kmh) && cur.wind_gusts_kmh >= 35) {
        return lang === 'en'
            ? `Strong gusts · ${formatWind(cur.wind_gusts_kmh, windUnit)}`
            : `阵风偏强 · ${formatWind(cur.wind_gusts_kmh, windUnit)}`;
    }

    if (Number.isFinite(cur.uv_index) && cur.uv_index >= 6) {
        return lang === 'en'
            ? `High UV (${cur.uv_index.toFixed(1)}) · Sun protection`
            : `紫外线强 (${cur.uv_index.toFixed(1)}) · 注意防晒`;
    }

    const aq = cur.air_quality;
    if (aq && Number.isFinite(aq.aqi) && aq.aqi > 100) {
        const info = formatAqiInfo(aq.aqi, lang);
        if (info) {
            return lang === 'en'
                ? `Air ${info.level} (AQI ${info.value}) · Limit outdoor`
                : `空气${info.level} (AQI ${info.value}) · 注意防护`;
        }
    }

    if (Number.isFinite(cur.visibility_km) && cur.visibility_km < 3) {
        return lang === 'en'
            ? `Low visibility ${cur.visibility_km.toFixed(1)} km`
            : `低能见度 ${cur.visibility_km.toFixed(1)} km · 注意行车`;
    }
    return '';
}

/**
 * Build orthogonal, non-overlapping bar-equipped rows for the Live Metrics section.
 *
 * Removes redundant derived/overlapping fields:
 * - Dew point (already captured by Humidity + Feels Like)
 * - Calm wind gusts (< 30 km/h, redundant alongside Wind)
 * - Duplicate AQI row when quantified PM2.5 (µg/m³) is available (falls back to AQI if PM2.5 absent)
 * - Nighttime near-zero UV (< 1.0 when is_night is true)
 *
 * Each row carries `[title, valueText, symbolicIconName, barRatio, barColor, iconColor]`.
 */
export function buildMetricRows(cur, tempUnit = 'c', windUnit = 'kmh', lang = 'zh') {
    if (!cur)
        return {ratioMetrics: [], textMetrics: [], metrics: []};

    const isEn = lang === 'en';
    const ratio01 = v => (Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0);
    const uv = Number.isFinite(Number(cur.uv_index)) ? Number(cur.uv_index) : 0;
    const uvLevel = isEn
        ? (uv >= 6 ? 'High' : (uv >= 3 ? 'Mod' : 'Low'))
        : (uv >= 6 ? '强' : (uv >= 3 ? '中' : '弱'));
    const showUv = !cur.is_night || uv >= 1;

    const clampPct = v => (Number.isFinite(Number(v)) ? Math.min(100, Math.max(0, Number(v))) : 0);
    const humidity = clampPct(cur.humidity_percent);
    const cloudPct = clampPct(cur.cloud_cover_percent);
    const windSpeed = Number.isFinite(Number(cur.wind_speed_kmh)) ? Number(cur.wind_speed_kmh) : 0;
    const windDir = Number.isFinite(Number(cur.wind_dir_deg)) ? Number(cur.wind_dir_deg) : 0;

    const hasVis = Number.isFinite(cur.visibility_km);
    const visTitle = isEn ? (hasVis ? 'Visibility' : 'Clouds') : (hasVis ? '能见度' : '云量');
    const visVal = hasVis ? `${cur.visibility_km.toFixed(1)} km` : `${cloudPct}%`;
    const visRatio = hasVis ? ratio01(cur.visibility_km / 20) : ratio01(cloudPct / 100);
    const visMetric = [
        visTitle,
        visVal,
        'view-reveal-symbolic',
        visRatio,
        '#93b8ff',
        '#a5b4fc',
    ];

    const windText = isEn
        ? `${windCompass(windDir, 'en')} ${formatWind(windSpeed, windUnit)}`
        : `${windCompass(windDir, 'zh')}风 ${formatWind(windSpeed, windUnit)}`;
    const windMetric = [
        isEn ? 'Wind' : '风力',
        windText,
        'weather-windy-symbolic',
        ratio01(windSpeed / 60),
        '#7dd3fc',
        '#7dd3fc',
    ];

    const hasStrongGust = Number.isFinite(cur.wind_gusts_kmh) && cur.wind_gusts_kmh >= 30;
    const gustMetric = hasStrongGust
        ? [isEn ? 'Gusts' : '阵风', formatWind(cur.wind_gusts_kmh, windUnit), 'weather-windy-symbolic',
            ratio01(cur.wind_gusts_kmh / 60), '#a5b4fc', '#a5b4fc']
        : null;

    const uvMetric = showUv
        ? [isEn ? 'UV Index' : '紫外线', `${uv.toFixed(1)} · ${uvLevel}`, 'weather-clear-symbolic',
            ratio01(uv / 11), tempZoneColor(uv * 3), '#f6d32d']
        : null;

    // Prefer physical PM2.5 (µg/m³) when available; fall back to AQI if only AQI exists.
    const pm25Info = cur.air_quality ? formatPm25Info(cur.air_quality.pm2_5, lang) : null;
    const aqiInfo = !pm25Info && cur.air_quality ? formatAqiInfo(cur.air_quality.aqi, lang) : null;
    const airMetric = pm25Info
        ? ['PM2.5', pm25Info.label, 'weather-fog-symbolic', pm25Info.ratio, pm25Info.color, pm25Info.color]
        : (aqiInfo
            ? [isEn ? 'Air Quality' : '空气', aqiInfo.label, 'weather-few-clouds-symbolic', aqiInfo.ratio, aqiInfo.color, aqiInfo.color]
            : null);

    const hasPressure = Number.isFinite(cur.pressure_hpa) && cur.pressure_hpa > 0;
    const pressureMetric = hasPressure
        ? [isEn ? 'Pressure' : '气压', `${Math.round(cur.pressure_hpa)} hPa`, 'power-profile-performance-symbolic',
            ratio01((cur.pressure_hpa - 960) / 90), '#c4b5fd', '#c4b5fd']
        : null;

    const ratioMetrics = [
        [isEn ? 'Humidity' : '湿度', `${humidity}%`, 'weather-showers-scattered-symbolic',
            ratio01(humidity / 100), '#67b2ff', '#67b2ff'],
        windMetric,
        ...(gustMetric ? [gustMetric] : []),
        ...(uvMetric ? [uvMetric] : []),
        ...(airMetric ? [airMetric] : []),
        ...(pressureMetric ? [pressureMetric] : []),
        visMetric,
    ];

    return {
        ratioMetrics,
        textMetrics: [],
        metrics: ratioMetrics,
    };
}

const LIGHT_ACCENT_MAP = Object.assign(Object.create(null), {
    '#67b2ff': '#0284c7',
    '#7dd3fc': '#0369a1',
    '#93b8ff': '#2563eb',
    '#a5b4fc': '#4f46e5',
    '#c4b5fd': '#7c3aed',
    '#f6d32d': '#b45309',
    '#a3e635': '#4d7c0f',
    '#57e389': '#15803d',
    '#ff7800': '#c2410c',
    '#e01b24': '#b91c1c',
    '#c084fc': '#7e22ce',
    '#5bc0eb': '#0284c7',
    '#62a0ea': '#1d4ed8',
});

/**
 * Adapt dark-mode pastel accent hex colors to high-contrast saturated tones
 * when rendered on a light popover surface.
 */
export function adaptAccentForTheme(hex, isLight) {
    if (!isLight || typeof hex !== 'string')
        return hex;
    return LIGHT_ACCENT_MAP[hex.trim().toLowerCase()] ?? hex;
}

const WARNING_BADGE_LABELS = Object.assign(Object.create(null), {
    red: ['红色预警', 'Red Alert'],
    orange: ['橙色预警', 'Orange Alert'],
    yellow: ['黄色预警', 'Yellow Alert'],
    blue: ['蓝色预警', 'Blue Alert'],
    gray: ['气象预警', 'Weather Alert'],
});

/**
 * Compact ISO-8601 / NMC warning publish timestamps (e.g. "2026-12-07T15:30+08:00"
 * or "2026/12/07 11:28") to clean "MM-DD HH:MM" display text.
 */
export function formatWarningIssuedAt(raw) {
    if (typeof raw !== 'string')
        return '';
    const trimmed = raw.trim();
    if (!trimmed)
        return '';
    const m = trimmed.match(/^\d{4}[-/](\d{2})[-/](\d{2})[T\s](\d{2}:\d{2})/);
    if (m)
        return `${m[1]}-${m[2]} ${m[3]}`;
    return trimmed;
}

/**
 * Format official regional/national weather warnings for the compact popover banner.
 * Returns null when no active official warnings exist.
 */
export function formatOfficialWarningBanner(warnings, lang = 'zh') {
    if (!Array.isArray(warnings) || warnings.length === 0)
        return null;
    const primary = warnings[0];
    if (!primary || typeof primary !== 'object')
        return null;
    const rawColor = String(primary.level_color ?? 'gray').trim().toLowerCase();
    const color = WARNING_BADGE_LABELS[rawColor] ? rawColor : 'gray';
    const pair = WARNING_BADGE_LABELS[color];
    const badge = lang === 'en' ? pair[1] : pair[0];
    const headline = String(primary.headline || primary.event || badge).trim();
    const metaParts = [primary.sender, formatWarningIssuedAt(primary.issued_at), primary.source]
        .map(v => (typeof v === 'string' ? v.trim() : ''))
        .filter(Boolean);
    const secondary = warnings.slice(1)
        .map(w => String(w?.headline || w?.event || '').trim())
        .filter(Boolean);
    const primaryDesc = typeof primary.description === 'string' ? primary.description.trim() : '';
    const detail = [primaryDesc, secondary.length > 0 ? secondary.join(' · ') : '']
        .filter(Boolean)
        .join('\n');
    const sig = warnings.map(w => `${w?.id ?? ''}:${w?.level_color ?? ''}`).join(',');
    return {
        color,
        badge,
        headline,
        extraCount: Math.max(0, warnings.length - 1),
        meta: metaParts.join(' · '),
        detail,
        sig,
    };
}
