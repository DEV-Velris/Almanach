-- FarmExport.lua  (v0.3)
-- Read-only exporter: writes the player's farm state as JSON files in
-- <profile>/modSettings/FS25_FarmExport/ for an external desktop app.
-- Never changes the game. The only engine hook is Farm.changeBalance, wrapped
-- to *observe* money movements (the original is always called first, unchanged).
-- API usage cross-checked against the GIANTS LuaDoc / script dump and the
-- MIT-licensed FS25_FarmMonitor (Cypris2010); code is original.
-- Scope: native game; Precision Farming is read opportunistically when present.
-- Multiplayer (v0.7, DRAFT, never run in a real multiplayer session): the mod must be in the server's mod list like any other
-- mod. Each human player's game writes its own JSON files on its own PC from the state the server replicates to it (client-reader).
-- A dedicated server writes nothing. See FarmExport.detectRole and the `mpdiag` section (what a client really receives).

local modName = g_currentModName or "FS25_FarmExport"

FarmExport = {}
FarmExport.VERSION  = "0.8.2.0"
FarmExport.SCHEMA   = 2
FarmExport.dir      = nil
FarmExport.seq      = 0
FarmExport.failed   = {}   -- section -> error message (logged once per failure streak)
FarmExport.storeCache = {}
FarmExport.fin      = {}   -- farmId -> { [statName] = { income, expense, count } }
FarmExport.maxSamples = 20 -- field sample points

-- milliseconds between exports, per section
FarmExport.sections = {
    { name = "farm",        every = 2000,  fn = "collectFarm", anyFarm = true },
    { name = "finances",    every = 5000,  fn = "collectFinances" },
    -- loans of the "Bank And Credit" mod (FS25_BankCredit): nothing is written when that mod is not loaded
    { name = "bank",        every = 10000, fn = "collectBank" },
    { name = "vehicles",    every = 3000,  fn = "collectVehicles" },
    { name = "storage",     every = 10000, fn = "collectStorage" },
    { name = "productions", every = 10000, fn = "collectProductions" },
    { name = "husbandries", every = 10000, fn = "collectHusbandries" },
    { name = "fields",      every = 30000, fn = "collectFields" },
    -- PF analysed share: ~115 ms per farmland in game -> only read while a menu is open (a hitch there is invisible), cached, writes no file
    { name = "pfsampled",   every = 2000,  fn = "collectPfSampled" },
    { name = "market",      every = 30000, fn = "collectMarket" },
    { name = "contracts",   every = 10000, fn = "collectContracts" },
    { name = "farmlands",   every = 60000, fn = "collectFarmlands" },
    -- outline of every field (static, written once the farmlands are ready, then skipped) and a slow round-robin crop/growth read of the
    -- fields the player does not own (6 fields per pass, ~2 ms) for the map screen
    { name = "fieldshapes", every = 30000, fn = "collectFieldShapes" },
    { name = "otherfields", every = 4000,  fn = "collectOtherFields" },
    { name = "placeables",  every = 60000, fn = "collectPlaceables" },
    { name = "rules",       every = 60000, fn = "collectRules", anyFarm = true },
    -- multiplayer diagnostic: what THIS game (client or host) can actually read. Nothing is written in single player or on a dedicated server.
    -- Runs at +30 s, then every 30 s for 10 minutes (the field density maps reach a joining client in batches, so the early reads are partial).
    { name = "mpdiag",      every = 30000, fn = "collectMpDiag", anyFarm = true, maxRuns = 20 },
    -- one-shot sections: written once, `every` ms after the mission started
    { name = "catalog",     every = 8000,  fn = "collectCatalog", once = true },
    { name = "probe",       every = 20000, fn = "collectProbe",   once = true },
}
for i, s in ipairs(FarmExport.sections) do
    s.timer = math.max(0, s.every - 400 * i) -- stagger the first tick over a few frames
end

addModEventListener(FarmExport)

-- ---------------------------------------------------------------------------
-- JSON encoder (arrays are tagged with arr(); everything else is an object)
-- ---------------------------------------------------------------------------

local ARR = {}
local function arr() return setmetatable({}, ARR) end

local escapes = { ['"'] = '\\"', ['\\'] = '\\\\', ['\n'] = '\\n', ['\r'] = '\\r', ['\t'] = '\\t' }
local function escapeStr(s)
    return (s:gsub('[%c"\\]', function(c)
        return escapes[c] or string.format("\\u%04x", string.byte(c))
    end))
end

local function encode(v, out)
    local t = type(v)
    if t == "nil" then
        out[#out + 1] = "null"
    elseif t == "boolean" then
        out[#out + 1] = v and "true" or "false"
    elseif t == "number" then
        if v ~= v or v == math.huge or v == -math.huge then
            out[#out + 1] = "null"
        elseif v == math.floor(v) and math.abs(v) < 1e15 then
            out[#out + 1] = string.format("%.0f", v)
        else
            out[#out + 1] = string.format("%.4f", v)
        end
    elseif t == "string" then
        out[#out + 1] = '"' .. escapeStr(v) .. '"'
    elseif t == "table" then
        if getmetatable(v) == ARR then
            out[#out + 1] = "["
            for i = 1, #v do
                if i > 1 then out[#out + 1] = "," end
                encode(v[i], out)
            end
            out[#out + 1] = "]"
        else
            local keys = {}
            for k in pairs(v) do keys[#keys + 1] = tostring(k) end
            table.sort(keys)
            out[#out + 1] = "{"
            local first = true
            for _, k in ipairs(keys) do
                local val = v[k]
                if val == nil then val = v[tonumber(k)] end
                if val ~= nil then -- nil-valued keys are dropped (absent field == null for the reader)
                    if not first then out[#out + 1] = "," end
                    first = false
                    out[#out + 1] = '"' .. escapeStr(k) .. '":'
                    encode(val, out)
                end
            end
            out[#out + 1] = "}"
        end
    else
        out[#out + 1] = "null"
    end
end

function FarmExport.toJSON(v)
    local out = {}
    encode(v, out)
    return table.concat(out)
end

-- ---------------------------------------------------------------------------
-- Helpers
-- ---------------------------------------------------------------------------

local function round(v, dec)
    if type(v) ~= "number" then return nil end
    local m = 10 ^ (dec or 0)
    return math.floor(v * m + 0.5) / m
end

local function safe(fn, ...)
    local ok, a, b = pcall(fn, ...)
    if ok then return a, b end
    return nil
end

-- obj:name(...) guarded: nil when obj or method is missing or the call errors
local function call(obj, name, ...)
    if obj == nil or type(obj) ~= "table" then return nil end
    local f = obj[name]
    if type(f) ~= "function" then return nil end
    local ok, a, b = pcall(f, obj, ...)
    if ok then return a, b end
    return nil
end

local function num(v)
    if type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge then return v end
    return nil
end

local function str(v)
    if type(v) == "string" then return v end
    return nil
end

-- Advanced Damage System (FS25_AdvancedDamageSystem). It zeroes the engine's damage amount on every vehicle it manages
-- and keeps its own overall condition (0..1). Read from sources of both 0.9.x and 0.12.x: the vehicle-level API
-- getIsADSExcluded / getConditionLevel / getCurrentStatus / getActiveBreakdowns exists in both.
-- Breakdown tables differ (0.9: stage, isActive; 0.12: breakdownProgress); only discovered ones (isVisible) are exported.
local function adsInfo(v)
    if v == nil or type(v.spec_AdvancedDamageSystem) ~= "table" then return nil end
    local ads = { excluded = call(v, "getIsADSExcluded") == true }
    local cond = num(call(v, "getConditionLevel"))
    if cond ~= nil then ads.condition = round(cond * 100, 1) end
    local status = str(call(v, "getCurrentStatus"))
    if status ~= nil then ads.status = (status:gsub("^ads_spec_state_", "")) end
    local bd = call(v, "getActiveBreakdowns")
    if type(bd) == "table" then
        local list = arr()
        for id, b in pairs(bd) do
            if type(b) == "table" and b.isVisible == true then
                list[#list + 1] = { id = tostring(id), stage = num(b.stage), progress = num(b.breakdownProgress) and round(b.breakdownProgress, 2) or nil, active = b.isActive }
            end
        end
        table.sort(list, function(a, b2) return a.id < b2.id end)
        ads.breakdowns = list
    end
    return ads
end

local function adsModVersion()
    if g_modManager == nil then return nil end
    local m = call(g_modManager, "getModByName", "FS25_AdvancedDamageSystem")
    return m ~= nil and str(m.version) or nil
end

-- enum table (name -> number) reverse lookup, built lazily per enum
local enumCache = {}
local function enumName(enum, value, key)
    if type(enum) ~= "table" or value == nil then return nil end
    local rev = enumCache[key]
    if rev == nil then
        rev = {}
        for k, v in pairs(enum) do
            if type(k) == "string" and type(v) == "number" and rev[v] == nil then rev[v] = k end
        end
        enumCache[key] = rev
    end
    return rev[value]
end

local function fillTypeName(idx)
    if g_fillTypeManager == nil or idx == nil then return "UNKNOWN" end
    return g_fillTypeManager:getFillTypeNameByIndex(idx) or "UNKNOWN"
end

local function fillTypeTitle(idx)
    if g_fillTypeManager == nil or idx == nil then return "?" end
    local ft = g_fillTypeManager:getFillTypeByIndex(idx)
    if ft ~= nil then return ft.title or ft.name or "?" end
    return "?"
end

local function nameOf(obj)
    if obj ~= nil and obj.getName ~= nil then
        return safe(obj.getName, obj) or "?"
    end
    return "?"
end

local function myFarmId()
    return g_currentMission:getFarmId()
end

-- A spectator (or a player not yet in a farm) has farm id 0 or nil: there is nothing of "his" to export.
local function hasFarm()
    local ok, id = pcall(myFarmId)
    return ok and type(id) == "number" and id > 0
end

-- Multiplayer role, read from the engine (flags per the Premiumlike LS25 guide: single = server+client, host = listen server =
-- server+client with isMultiplayer, client = client only, dedicated = g_dedicatedServer set). Every flag is also exported by mpdiag so a
-- wrong assumption shows up in the first real test.
function FarmExport.detectRole()
    local m = g_currentMission
    local mdi = (m ~= nil and type(m.missionDynamicInfo) == "table") and m.missionDynamicInfo or nil
    local isServer = call(m, "getIsServer") == true
    local isClient = call(m, "getIsClient") == true
    local dedicated = g_dedicatedServer ~= nil
    local viaDedicated = m ~= nil and m.connectedToDedicatedServer == true
    local multi = dedicated or viaDedicated or (mdi ~= nil and mdi.isMultiplayer == true) or (isClient and not isServer)
    local name
    if dedicated then name = "dedicated"
    elseif not multi then name = "single"
    elseif isServer then name = "host"
    else name = "client" end
    return {
        name = name, isServer = isServer, isClient = isClient, dedicated = dedicated, multiplayer = multi == true,
        connectedToDedicatedServer = viaDedicated, serverName = mdi ~= nil and str(mdi.serverName) or nil,
    }
end

local function ownedBy(obj, farmId)
    local o = obj.ownerFarmId
    if o == nil and obj.getOwnerFarmId ~= nil then o = safe(obj.getOwnerFarmId, obj) end
    return o == farmId
end

local function uidOf(p)
    return call(p, "getUniqueId") or ""
end

-- scalar fields of a table (numbers, bools, short strings); skips tables/functions
local function scalarFields(t, cap)
    local d = {}
    if type(t) ~= "table" then return d end
    local n = 0
    for k, v in pairs(t) do
        if type(k) == "string" then
            local tv = type(v)
            if tv == "number" then
                if num(v) ~= nil then d[k] = round(v, 4); n = n + 1 end
            elseif tv == "boolean" then
                d[k] = v; n = n + 1
            elseif tv == "string" and #v <= 80 then
                d[k] = v; n = n + 1
            end
            if n >= (cap or 60) then break end
        end
    end
    return d
end

-- nested numeric dump (depth-limited) for engine stat tables whose layout is not documented
local function deepNumbers(t, depth, cap)
    local d, n = {}, 0
    if type(t) ~= "table" then return d end
    for k, v in pairs(t) do
        if n >= (cap or 120) then break end
        local key = tostring(k)
        local tv = type(v)
        if tv == "number" then
            if num(v) ~= nil then d[key] = round(v, 3); n = n + 1 end
        elseif tv == "boolean" then
            d[key] = v; n = n + 1
        elseif tv == "table" and depth > 0 and key ~= "__index" then
            local sub = deepNumbers(v, depth - 1, 40)
            if next(sub) ~= nil then d[key] = sub; n = n + 1 end
        end
    end
    return d
end

-- info rows as returned by getConditionInfos / getFoodInfos / getAnimalInfos / cluster:addInfos
local function infoRows(list)
    local out = arr()
    if type(list) ~= "table" then return out end
    for _, i in ipairs(list) do
        if type(i) == "table" then
            out[#out + 1] = {
                title    = str(i.title) or str(i.text) or "",
                value    = num(i.value),
                text     = str(i.valueText) or str(i.text),
                ratio    = round(num(i.ratio), 3),
                capacity = num(i.capacity) and round(i.capacity) or nil,
                inverted = i.invertedBar == true or nil,
                unit     = str(i.customUnitText),
            }
        end
    end
    return out
end

function FarmExport.writeFile(name, payload)
    local f = io.open(FarmExport.dir .. name .. ".json", "w")
    if f == nil then
        if not FarmExport.failed["io:" .. name] then
            FarmExport.failed["io:" .. name] = "cannot open file"
            print("[FarmExport] ERROR: cannot open " .. FarmExport.dir .. name .. ".json")
        end
        return
    end
    f:write(FarmExport.toJSON(payload))
    f:close()
end

function FarmExport.gameTime()
    local env = g_currentMission.environment
    if env == nil then return nil end
    return {
        day          = env.currentDay,
        monotonicDay = env.currentMonotonicDay,
        dayTime      = env.dayTime,
        hour         = env.currentHour,
        minute       = env.currentMinute,
        period       = env.currentPeriod,
        dayInPeriod  = env.currentDayInPeriod,
        year         = env.currentYear,
        daysPerPeriod = env.daysPerPeriod,
    }
end

function FarmExport.header(section)
    FarmExport.seq = FarmExport.seq + 1
    return {
        schema   = FarmExport.SCHEMA,
        mod      = FarmExport.VERSION,
        section  = section,
        seq      = FarmExport.seq,
        wall     = getDate and getDate("%Y-%m-%dT%H:%M:%S") or nil,
        gameTime = FarmExport.gameTime(),
        farmId   = myFarmId(),
        role     = FarmExport.role and FarmExport.role.name or nil, -- single | host | client (never dedicated: nothing is written there)
    }
end

-- ---------------------------------------------------------------------------
-- Money observer: wraps Farm.changeBalance, calls the original first, then logs
-- the movement per MoneyType (session totals). Any failure here is swallowed.
-- ---------------------------------------------------------------------------

function FarmExport.installMoneyObserver()
    if FarmExport.origChangeBalance ~= nil then return end
    if Farm == nil or type(Farm.changeBalance) ~= "function" then return end
    local orig = Farm.changeBalance
    FarmExport.origChangeBalance = orig
    Farm.changeBalance = function(farm, amount, moneyType, ...)
        local r1, r2 = orig(farm, amount, moneyType, ...)
        pcall(function()
            if type(amount) ~= "number" or amount == 0 then return end
            local fid = farm.farmId
            if fid == nil or fid == 0 then return end
            FarmExport.moneyHits = (FarmExport.moneyHits or 0) + 1
            local key = "other"
            if type(moneyType) == "table" then
                key = moneyType.statistic or moneyType.name or moneyType.title or tostring(moneyType.id or "other")
            end
            local perFarm = FarmExport.fin[fid]
            if perFarm == nil then perFarm = {}; FarmExport.fin[fid] = perFarm end
            local e = perFarm[key]
            if e == nil then e = { income = 0, expense = 0, count = 0 }; perFarm[key] = e end
            if amount > 0 then e.income = e.income + amount else e.expense = e.expense - amount end
            e.count = e.count + 1
        end)
        return r1, r2
    end
end

function FarmExport.removeMoneyObserver()
    if FarmExport.origChangeBalance ~= nil and Farm ~= nil then
        Farm.changeBalance = FarmExport.origChangeBalance
    end
    FarmExport.origChangeBalance = nil
end

-- ---------------------------------------------------------------------------
-- Lifecycle
-- ---------------------------------------------------------------------------

function FarmExport:loadMap(name)
    FarmExport.role = FarmExport.detectRole()
    if FarmExport.role.dedicated then
        -- no player, no dashboard: a dedicated server must not spend CPU or touch the disk for this
        FarmExport.disabled = true
        print("[FarmExport] v" .. FarmExport.VERSION .. " dedicated server: export disabled, nothing is written here")
        return
    end
    FarmExport.dir = getUserProfileAppPath() .. "modSettings/" .. modName .. "/"
    createFolder(FarmExport.dir)
    FarmExport.installMoneyObserver()
    print("[FarmExport] v" .. FarmExport.VERSION .. " loaded, role " .. FarmExport.role.name .. ", output: " .. FarmExport.dir)
end

function FarmExport:deleteMap()
    FarmExport.removeMoneyObserver()
    if FarmExport.dir ~= nil then
        FarmExport.writeFile("status", {
            schema = FarmExport.SCHEMA, mod = FarmExport.VERSION, running = false,
            wall = getDate and getDate("%Y-%m-%dT%H:%M:%S") or nil,
        })
    end
end

function FarmExport.writeStatus()
    local errs = {}
    for k, v in pairs(FarmExport.failed) do errs[k] = tostring(v) end
    FarmExport.writeFile("status", {
        schema = FarmExport.SCHEMA, mod = FarmExport.VERSION, running = true,
        wall = getDate and getDate("%Y-%m-%dT%H:%M:%S") or nil,
        seq = FarmExport.seq,
        errors = errs,
        timingMs = FarmExport.timing, -- per section: last / max duration in ms of collect + encode + write, and run count
    })
end

FarmExport.statusTimer = 0
FarmExport.timing = {}

-- high resolution clock in seconds: engine getTimeSec (os.clock is not available in the game sandbox)
function FarmExport.now()
    if type(getTimeSec) == "function" then
        local ok, t = pcall(getTimeSec)
        if ok and type(t) == "number" then return t end
    end
    if os ~= nil and type(os.clock) == "function" then return os.clock() end
    return nil
end

function FarmExport.runSection(s)
    -- spectator / no farm yet: only the sections that say something useful without a farm (connection heartbeat, rules, diagnostic)
    if not s.anyFarm and not hasFarm() then return end
    local t0 = FarmExport.now()
    local ok, data = pcall(FarmExport[s.fn], FarmExport)
    if ok and data ~= nil then
        local payload = FarmExport.header(s.name)
        payload.data = data
        FarmExport.writeFile(s.name, payload)
        FarmExport.failed[s.name] = nil
        local t1 = FarmExport.now()
        if t0 ~= nil and t1 ~= nil then
            local ms = (t1 - t0) * 1000
            local tm = FarmExport.timing[s.name]
            if tm == nil then tm = { last = 0, max = 0, runs = 0 }; FarmExport.timing[s.name] = tm end
            tm.last = round(ms, 2)
            tm.max = math.max(tm.max, tm.last)
            tm.runs = tm.runs + 1
            -- watchdog: a pass slower than 40 ms (about 2.5 frames) gets its interval doubled, up to x4
            if ms > 40 and s.name ~= "pfsampled" and not FarmExport.pfForceAll then
                s.baseEvery = s.baseEvery or s.every
                if s.every < s.baseEvery * 4 then
                    s.every = s.every * 2
                    print(string.format("[FarmExport] section '%s' took %.0f ms: interval raised to %d ms", s.name, ms, s.every))
                end
            end
        end
    elseif not ok then
        if FarmExport.failed[s.name] == nil then
            print("[FarmExport] ERROR in section '" .. s.name .. "': " .. tostring(data))
        end
        FarmExport.failed[s.name] = tostring(data)
    end
end

-- Heavy reads happen while the loading screen is still up, so the player never sees the freeze:
--  phase "loaded"  (Mission00.loadMission00Finished: world loaded, the game waits for the player to press Start):
--                  read the PF analysed share of every farmland (~115 ms each, ~3.5 s total). If PF or the farmlands are not ready
--                  yet, nothing is kept and phase "start" retries.
--  phase "start"   (Mission00.onStartMission: after the click on Start): first export of every regular section (cheap, ~60 ms)
--                  + PF reads that phase "loaded" could not do. One-shot sections (catalog, probe) keep their later schedule.
-- Errors are caught per section; the normal schedule continues afterwards.
function FarmExport.prefill(phase)
    if FarmExport.dir == nil then return end
    phase = phase or "start"
    local t0 = FarmExport.now()
    -- hook log for mpdiag: do these hooks fire on a client, and when (ms since the mission object exists)?
    FarmExport.hookLog = FarmExport.hookLog or {}
    FarmExport.hookLog[#FarmExport.hookLog + 1] = { phase = phase, timeMs = g_currentMission and num(g_currentMission.time) or nil }
    -- A client joining a server: the field density maps are still streaming in, so a forced all-at-once read would freeze the join
    -- for ~3.5 s to read mostly empty fields. Clients keep the normal incremental schedule (menu-gated PF reads, 6 other fields / 4 s).
    local clientOnly = FarmExport.role ~= nil and FarmExport.role.name == "client"
    if phase == "loaded" then
        if clientOnly then return end
        if FarmExport.pfPrefilled then return end
        FarmExport.pfForceAll = true
        local order = {}
        for _, s in ipairs(FarmExport.sections) do if s.name == "pfsampled" then order[1] = s end end
        local ok, err = pcall(FarmExport.runSection, order[1])
        FarmExport.pfForceAll = false
        if not ok then print("[FarmExport] prefill(loaded) error: " .. tostring(err)) end
        FarmExport.pfPrefilled = next(FarmExport.pfSampled) ~= nil
        local t1 = FarmExport.now()
        local n = 0
        for _ in pairs(FarmExport.pfSampled) do n = n + 1 end
        print(string.format("[FarmExport] prefill(loaded): %d farmlands read in %.0f ms%s", n,
            (t0 ~= nil and t1 ~= nil) and (t1 - t0) * 1000 or -1, FarmExport.pfPrefilled and "" or " (PF or farmlands not ready, retry at start)"))
        FarmExport.timing = {}
        return
    end
    if FarmExport.prefilled then return end
    FarmExport.prefilled = true
    FarmExport.pfForceAll = not clientOnly
    local order = {}
    for _, s in ipairs(FarmExport.sections) do if s.name == "pfsampled" then order[#order + 1] = s end end
    for _, s in ipairs(FarmExport.sections) do if s.name ~= "pfsampled" and not s.once then order[#order + 1] = s end end
    for _, s in ipairs(order) do
        local ok, err = pcall(FarmExport.runSection, s)
        if not ok then print("[FarmExport] prefill error in '" .. s.name .. "': " .. tostring(err)) end
        s.timer = 0
    end
    FarmExport.pfForceAll = false
    local t1 = FarmExport.now()
    local parts = {}
    for name, tm in pairs(FarmExport.timing) do parts[#parts + 1] = string.format("%s %.0f", name, tm.last) end
    table.sort(parts)
    FarmExport.timing = {}
    FarmExport.writeStatus()
    if t0 ~= nil and t1 ~= nil then
        print(string.format("[FarmExport] prefill(start) done in %.0f ms (%s)", (t1 - t0) * 1000, table.concat(parts, ", ")))
    end
end

local function hookMission(fnName, phase)
    if Mission00 ~= nil and Mission00[fnName] ~= nil and Utils ~= nil and Utils.appendedFunction ~= nil then
        Mission00[fnName] = Utils.appendedFunction(Mission00[fnName], function()
            local ok, err = pcall(FarmExport.prefill, phase)
            if not ok then print("[FarmExport] prefill(" .. phase .. ") failed: " .. tostring(err)) end
        end)
    end
end
hookMission("loadMission00Finished", "loaded")
hookMission("onStartMission", "start")

function FarmExport:update(dt)
    local mission = g_currentMission
    if FarmExport.disabled or mission == nil or not mission.isMissionStarted or FarmExport.dir == nil then return end

    for _, s in ipairs(FarmExport.sections) do
        if not s.done then
            s.timer = s.timer + dt
            if s.timer >= s.every then
                s.timer = 0
                if s.once then s.done = true end
                if s.maxRuns ~= nil then
                    s.runs = (s.runs or 0) + 1
                    if s.runs >= s.maxRuns then s.done = true end
                end
                FarmExport.runSection(s)
            end
        end
    end

    FarmExport.statusTimer = FarmExport.statusTimer + dt
    if FarmExport.statusTimer >= 5000 then
        FarmExport.statusTimer = 0
        FarmExport.writeStatus()
    end
end

-- ---------------------------------------------------------------------------
-- Section: farm (money, calendar, weather + forecast, savegame, game settings)
-- ---------------------------------------------------------------------------

local function weatherTypeName(idx)
    if idx == nil then return nil end
    return enumName(WeatherType, idx, "WeatherType") or tostring(idx)
end

local function windCardinal(deg)
    if deg == nil then return nil end
    local dirs = { "N", "NE", "E", "SE", "S", "SW", "W", "NW" }
    return dirs[math.floor(((deg % 360) / 45) + 0.5) % 8 + 1]
end

local function deg360(d)
    if type(d) ~= "number" then return nil end
    return round(d % 360)
end

local function collectWeather(env)
    local w = env.weather
    if w == nil then return nil end
    local d = {
        temperature   = safe(function() return round(w:getCurrentTemperature(), 1) end),
        rainScale     = safe(function() return round(w:getRainFallScale(), 3) end),
        isRaining     = safe(function() return w:getIsRaining() end),
        groundWetness = safe(function() return round(w:getGroundWetness(), 3) end),
        windSpeed     = safe(function() return round(w:getCurrentWindSpeed() * 3.6, 1) end),
        snowHeight    = safe(function() return round(g_currentMission.snowSystem.height, 3) end),
        isSunOn       = env.isSunOn,
    }
    local fc = w.forecast
    if fc ~= nil then
        local cur = call(fc, "getCurrentWeather")
        if type(cur) == "table" then
            d.type         = weatherTypeName(cur.forecastType)
            d.windDir      = deg360(cur.windDirection)
            d.windCardinal = windCardinal(cur.windDirection)
            if d.temperature == nil then d.temperature = round(cur.temperature, 1) end
            if d.windSpeed == nil and cur.windSpeed then d.windSpeed = round(cur.windSpeed * 3.6, 1) end
        end
        local hourly = arr()
        for i = 0, 23 do
            local h = call(fc, "getHourlyForecast", i)
            if type(h) ~= "table" then break end
            do
                hourly[#hourly + 1] = {
                    type = weatherTypeName(h.forecastType),
                    temperature = round(h.temperature, 1),
                    windSpeed = h.windSpeed and round(h.windSpeed * 3.6, 1) or nil,
                    windDir = deg360(h.windDirection),
                    timeMs = h.time,
                }
            end
        end
        d.hourly = hourly
        local daily = arr()
        for i = 1, 7 do
            local x = call(fc, "getDailyForecast", i)
            if type(x) == "table" then
                daily[#daily + 1] = {
                    type = weatherTypeName(x.forecastType),
                    high = round(x.highTemperature, 1), low = round(x.lowTemperature, 1),
                    windSpeed = x.windSpeed and round(x.windSpeed * 3.6, 1) or nil,
                    windDir = deg360(x.windDirection),
                    day = x.day,
                    period = call(env, "getPeriodFromDay", x.day),
                    dayInPeriod = call(env, "getDayInPeriodFromDay", x.day),
                }
            end
        end
        d.daily = daily
    end
    return d
end

local SETTING_KEYS = {
    "economicDifficulty", "plannedDaysPerPeriod", "timeScale", "plowingRequiredEnabled",
    "limeRequired", "weedsEnabled", "stonesEnabled", "fuelUsage", "helperBuySeeds",
    "helperBuyFertilizer", "helperBuyFuel", "helperSlurrySource", "helperManureSource",
    "trafficEnabled", "treeGrowthEnabled", "fixedSeasonalVisuals", "dirtInterval",
    "isSnowEnabled", "automaticMotorStartEnabled", "stopAndGoBraking",
}

function FarmExport:collectFarm()
    local mission = g_currentMission
    local mi      = mission.missionInfo
    local farmId  = myFarmId()
    local farm    = g_farmManager and g_farmManager:getFarmById(farmId)
    local env     = mission.environment

    local d = {
        running  = true,
        farmName = farm and farm.name or nil,
        money    = farm and farm.money or nil,
        loan     = farm and farm.loan or nil,
        loanMax  = (farm and num(farm.loanMax)) or (mi and num(mi.loanMax)) or nil,
        savegame = {
            directory = mi and mi.savegameDirectory or nil,
            index     = mi and mi.savegameIndex or nil,
            map       = mi and (mi.mapTitle or (mi.map and mi.map.title)) or nil,
            mapId     = mi and mi.mapId or nil,
            playTime  = mi and num(mi.playTime) or nil,
            saveDate  = mi and str(mi.saveDate) or nil,
        },
        sessionTimeMs = num(mission.time),
    }
    -- multiplayer info for the app: a client that just joined still receives the world (field maps stream in over several minutes)
    local role = FarmExport.role or FarmExport.detectRole()
    d.mp = { role = role.name, multiplayer = role.multiplayer, serverName = role.serverName, hasFarm = farmId ~= nil and farmId > 0 }

    d.settings = {}
    if mi ~= nil then
        for _, k in ipairs(SETTING_KEYS) do
            local v = mi[k]
            local tv = type(v)
            if tv == "number" or tv == "boolean" or tv == "string" then d.settings[k] = v end
        end
    end
    d.timeScale = mi and mi.timeScale or nil

    if env ~= nil then
        d.calendar = {
            currentSeason = num(env.currentSeason),
            currentVisualPeriod = num(env.currentVisualPeriod),
            isSunOn = env.isSunOn,
        }
        d.weather = collectWeather(env)
    end

    -- farm-wide counters
    local counts = { fieldsOwned = 0, farmlandsOwned = 0, areaHa = 0 }
    if g_farmlandManager ~= nil then
        for _, fl in pairs(g_farmlandManager.farmlands or {}) do
            if fl.farmId == farmId then
                counts.farmlandsOwned = counts.farmlandsOwned + 1
                counts.areaHa = counts.areaHa + (fl.areaInHa or 0)
                if fl.field ~= nil then counts.fieldsOwned = counts.fieldsOwned + 1 end
            end
        end
    end
    counts.areaHa = round(counts.areaHa, 2)
    d.counts = counts
    return d
end

-- ---------------------------------------------------------------------------
-- Section: finances (session income/expenses per money type + engine stats)
-- ---------------------------------------------------------------------------

function FarmExport:collectFinances()
    local farmId = myFarmId()
    local farm   = g_farmManager and g_farmManager:getFarmById(farmId)
    local d = { money = farm and farm.money or nil, loan = farm and farm.loan or nil }

    -- observed since this game session started (not since the savegame was created)
    local byType, inc, exp = {}, 0, 0
    for key, e in pairs(FarmExport.fin[farmId] or {}) do
        byType[key] = { income = round(e.income), expense = round(e.expense), count = e.count }
        inc = inc + e.income
        exp = exp + e.expense
    end
    d.session = { income = round(inc), expense = round(exp), net = round(inc - exp), byType = byType }
    -- Farm.changeBalance runs where the money is booked (the server). A pure client may never see the hook fire, so the per-type
    -- session totals above are then incomplete: `observed` tells the app whether they can be trusted.
    local role = FarmExport.role
    d.session.observed = (role ~= nil and role.isServer) or (FarmExport.moneyHits or 0) > 0

    -- engine-side stats (layout varies, so dumped generically; see probe.json)
    if farm ~= nil and type(farm.stats) == "table" then
        local st = farm.stats
        d.stats = {
            statistics = deepNumbers(st.statistics, 2, 150),
            finances   = deepNumbers(st.finances, 2, 150),
        }
        local hist = st.financesHistory or st.financeHistory
        if type(hist) == "table" then
            local rows = arr()
            local n = #hist
            for i = math.max(1, n - 13), n do -- last 14 days
                rows[#rows + 1] = deepNumbers(hist[i], 1, 60)
            end
            d.stats.history = rows
        end
    end
    return d
end

-- ---------------------------------------------------------------------------
-- Section: bank (mod FS25_BankCredit "Bank And Credit" by Squallqt, read from its sources 1.1.0.1)
-- The mod replaces the vanilla loan (farm.loan is cleared at game start) with its own manager at g_currentMission.bankManager:
--   repository (loans), rateModel (base rate, trend, history), bankService / ledger (equity, portfolio), creditService, annualReport.
-- Loans: type 1 annuity, 2 bullet, 3 revolving (amount = credit limit, restAmount = drawn); risk 1 low .. 5 refused.
-- Read only. Everything is guarded: if the mod changes its internals, the section degrades instead of failing.
-- ---------------------------------------------------------------------------

local function bankModVersion()
    if g_modManager == nil then return nil end
    local m = call(g_modManager, "getModByName", "FS25_BankCredit")
    return m ~= nil and str(m.version) or nil
end

local function bankPresent()
    return type(g_modIsLoaded) == "table" and g_modIsLoaded["FS25_BankCredit"] == true
        and g_currentMission ~= nil and type(g_currentMission.bankManager) == "table"
end

function FarmExport:collectBank()
    if not bankPresent() then return nil end
    local bm = g_currentMission.bankManager
    local farmId = myFarmId()
    local d = { version = bankModVersion() }

    local rm = bm.rateModel
    if type(rm) == "table" then
        local hist = arr()
        for _, h in ipairs(type(rm.rateHistory) == "table" and rm.rateHistory or {}) do
            hist[#hist + 1] = { year = num(h.year), rate = num(h.rate) }
        end
        d.rate = { base = num(rm.currentRate), trend = num(rm.trend), trendMonthsRemaining = num(rm.trendMonthsRemaining), history = hist }
        -- rate the bank would apply per risk tier (1..4) and loan type (1..3): base + risk surcharge + type spread
        local table_ = {}
        for risk = 1, 4 do
            for lt = 1, 3 do
                local r = call(rm, "getRateForRiskAndType", risk, lt)
                if num(r) ~= nil then table_[tostring(risk) .. "-" .. tostring(lt)] = round(r, 2) end
            end
        end
        d.rate.byRiskType = table_
    end

    local st = g_currentMission.bankSettings
    if type(st) == "table" then
        d.settings = {
            initialCapital = num(st.initialCapital), leverageRatio = num(st.leverageRatio), dynamicRate = st.dynamicRate,
            baseInterestRate = num(st.baseInterestRate), earlyRepaymentPenalty = num(st.earlyRepaymentPenalty),
        }
    end

    local bs, lg = bm.bankService, bm.ledger
    if type(lg) == "table" then
        d.bank = {
            equity = round(num(lg.equity)), initialCapital = round(num(lg.initialCapital)),
            totalInterestEarned = round(num(lg.totalInterestEarned)), totalOutstanding = round(num(lg.totalOutstanding)),
            portfolioByRisk = arr(),
        }
        for i = 1, 4 do d.bank.portfolioByRisk[i] = round(num(lg.portfolioByRisk and lg.portfolioByRisk[i])) or 0 end
        if type(bs) == "table" then
            d.bank.totalCapacity = round(call(bs, "getTotalCapacity"))
            d.bank.availableCapacity = round(call(bs, "getAvailableCapacity"))
            d.bank.concentrationLimit = round(call(bs, "getConcentrationLimit"))
            d.bank.lossProvision = round(call(bs, "getLossProvision"))
            d.bank.coverageRatio = round(call(bs, "getCoverageRatio"), 2) -- null = no provision yet
        end
    end

    -- this farm's loans (the paid-off ones are kept: the app lists the last few)
    local loans = arr()
    local repo = bm.repository
    local exposure = 0
    if type(repo) == "table" then
        local list = call(repo, "getByFarm", farmId) or {}
        table.sort(list, function(a, b) return (a.id or 0) < (b.id or 0) end)
        for _, l in ipairs(list) do
            local o = {
                id = num(l.id), type = num(l.type), amount = round(num(l.amount)), restAmount = round(num(l.restAmount), 2),
                interestRate = num(l.interestRate), riskLevel = num(l.riskLevel), duration = num(l.duration), restDuration = num(l.restDuration),
                dscr = num(l.dscr), ltv = num(l.ltv), paidOff = l.paidOff == true, createdDay = num(l.createdDay),
                monthlyPayment = round(num(l.monthlyPayment), 2),
            }
            loans[#loans + 1] = o
            if not o.paidOff and o.restAmount ~= nil then exposure = exposure + o.restAmount end
        end
    end
    d.loans = loans
    d.outstanding = round(exposure, 2)

    -- credit standing of the farm. Asset valuation walks vehicles / placeables / animals / silos: cached for 2 minutes.
    local cs, it = bm.creditService, bm.incomeTracker
    if type(it) == "table" then
        d.avgIncome = round(call(it, "getSafeAvgIncome", farmId))
        d.hasIncomeHistory = call(it, "hasHistory", farmId)
    end
    local c = FarmExport.bankCache
    local nowMs = (g_time or 0)
    if c == nil or c.farmId ~= farmId or nowMs - c.t > 120000 or nowMs < c.t then
        c = { t = nowMs, farmId = farmId }
        if type(cs) == "table" and type(repo) == "table" then
            c.assets = round(call(cs, "getLiquidatedAssets", farmId, repo))
            c.borrowerLimit = round(call(cs, "getBorrowerLimit", farmId, repo))
            if type(bs) == "table" then
                c.effectiveLimit = round(call(cs, "getEffectiveLimit", farmId, call(bs, "getAvailableCapacity") or 0, repo, bs))
            end
        end
        FarmExport.bankCache = c
    end
    d.assets, d.borrowerLimit, d.effectiveLimit = c.assets, c.borrowerLimit, c.effectiveLimit

    -- per game year: interest and principal paid, loans opened / closed
    local ar = bm.annualReport
    if type(ar) == "table" and type(ar.data) == "table" and type(ar.data[farmId]) == "table" then
        local years = arr()
        local ys = {}
        for y in pairs(ar.data[farmId]) do ys[#ys + 1] = y end
        table.sort(ys)
        for _, y in ipairs(ys) do
            local r = ar.data[farmId][y]
            years[#years + 1] = { year = y, interestPaid = round(num(r.interestPaid)), principalPaid = round(num(r.principalPaid)),
                                  loansOpened = num(r.loansOpened), loansClosed = num(r.loansClosed) }
        end
        d.years = years
    end
    return d
end

-- ---------------------------------------------------------------------------
-- Section: vehicles
-- ---------------------------------------------------------------------------

local function storeInfo(vehicle)
    local xml = vehicle.configFileName
    if xml == nil then return nil end
    local c = FarmExport.storeCache[xml]
    if c ~= nil then return c end
    c = { category = "", brand = "", price = 0, name = "" }
    if g_storeManager ~= nil then
        local si = safe(g_storeManager.getItemByXMLFilename, g_storeManager, xml)
        if si ~= nil then
            c.category = si.categoryName or ""
            c.price    = si.price or 0
            c.name     = si.name or ""
            if si.brandIndex ~= nil and g_brandManager ~= nil then
                local b = safe(g_brandManager.getBrandByIndex, g_brandManager, si.brandIndex)
                c.brand = b and b.title or ""
            end
        end
    end
    FarmExport.storeCache[xml] = c
    return c
end

local FUEL_TYPES = { "DIESEL", "ELECTRICCHARGE", "METHANE", "DEF" }

-- returns fuels (diesel/electric/methane/def tanks) and loads (every other fill unit)
local function fillUnitsOf(vehicle)
    local spec = vehicle.spec_fillUnit
    if spec == nil or spec.fillUnits == nil then return nil, nil end
    local fuelIdx = {}
    for _, n in ipairs(FUEL_TYPES) do
        local idx = g_fillTypeManager:getFillTypeIndexByName(n)
        if idx ~= nil then fuelIdx[idx] = n end
    end
    local fuels, loads = arr(), arr()
    for i, fu in ipairs(spec.fillUnits) do
        local cap = fu.capacity or 0
        if cap > 0 and cap < 1e9 then
            local fn = fuelIdx[fu.fillType]
            local ftn = fillTypeName(fu.fillType)
            if fn ~= nil then
                fuels[#fuels + 1] = { type = fn, level = round(fu.fillLevel or 0, 1), capacity = round(cap, 1) }
            elseif ftn == "AIR" or (ftn == "UNKNOWN" and (fu.fillLevel or 0) <= 0) then
                -- compressed-air tanks and empty tool units carry no information
            elseif #loads < 10 then
                loads[#loads + 1] = {
                    unit = i, fillType = fillTypeName(fu.fillType), title = fillTypeTitle(fu.fillType),
                    level = round(fu.fillLevel or 0, 1), capacity = round(cap, 1),
                }
            end
        end
    end
    return fuels, loads
end

local function isPallet(v)
    return v.isPallet == true
end

local function moneyOf(v, dec)
    if num(v) == nil then return nil end
    return round(v, dec or 0)
end

function FarmExport:collectVehicles()
    local result = arr()
    local farmId = myFarmId()
    local vs = g_currentMission.vehicleSystem
    if vs == nil then return result end

    for _, v in pairs(vs.vehicles) do
        if v.rootNode ~= nil and v.finishedLoading ~= false and not isPallet(v) and ownedBy(v, farmId) then
            local x, y, z = getWorldTranslation(v.rootNode)
            local si = storeInfo(v)
            local root = v.rootVehicle
            local mot = v.spec_motorized
            local fuels, loads = fillUnitsOf(v)

            local attached
            if v.spec_attacherJoints ~= nil then
                local list = call(v, "getAttachedImplements")
                if type(list) == "table" then
                    attached = arr()
                    for _, imp in ipairs(list) do
                        local o = imp.object
                        if o ~= nil then attached[#attached + 1] = o.uniqueId or tostring(o.rootNode) end
                    end
                end
            end

            local entry = {
                id        = v.uniqueId or tostring(v.rootNode),
                name      = nameOf(v),
                fullName  = call(v, "getFullName"),
                storeName = si and si.name or nil,
                brand     = si and si.brand or "",
                category  = si and si.category or "",
                typeName  = v.typeName,
                motorized = mot ~= nil,
                x = round(x, 1), y = round(y, 1), z = round(z, 1),
                speed     = round(num(call(v, "getLastSpeed")) or 0, 1),
                motorOn   = call(v, "getIsMotorStarted") == true,
                entered   = call(v, "getIsEntered") == true,
                ai        = call(v, "getIsAIActive") == true,
                turnedOn  = call(v, "getIsTurnedOn") == true,
                fuels     = fuels,
                loads     = loads,
                damage    = round((num(call(v, "getDamageAmount")) or 0) * 100, 1),
                wear      = round((num(call(v, "getWearTotalAmount")) or 0) * 100, 1),
                dirt      = round((num(call(v, "getDirtAmount")) or 0) * 100, 1),
                hours     = v.operatingTime and round(v.operatingTime / 3600000, 2) or nil, -- ms in engine (Vehicle.calculateSellPrice)
                age       = v.age,
                newPrice  = si and si.price or nil,
                price     = moneyOf(call(v, "getPrice")) or v.price,
                sellValue = moneyOf(call(v, "getSellPrice")),
                repairCost = moneyOf(call(v, "getRepairPrice")),
                dailyUpkeep = moneyOf(call(v, "getDailyUpkeep"), 2),
                propertyState = v.propertyState,
                leased    = VehiclePropertyState ~= nil and v.propertyState == VehiclePropertyState.LEASED or false,
                missionVehicle = VehiclePropertyState ~= nil and v.propertyState == VehiclePropertyState.MISSION or false, -- loaned by a contract
                propertyName = enumName(VehiclePropertyState, v.propertyState, "VehiclePropertyState"),
                mass      = moneyOf(call(v, "getTotalMass"), 2),
                rootId    = (root ~= nil and root ~= v) and (root.uniqueId or tostring(root.rootNode)) or nil,
                attached  = attached,
                ads       = adsInfo(v),
            }

            if mot ~= nil then
                local motor = mot.motor
                entry.motor = {
                    loadPct   = round((num(mot.smoothedLoadPercentage) or 0) * 100, 1),
                    fuelUsage = round(num(mot.lastFuelUsageDisplay) or num(mot.lastFuelUsage) or 0, 1), -- l/h
                    defUsage  = round(num(mot.lastDefUsage), 2),
                    temperature = type(mot.motorTemperature) == "table" and round(num(mot.motorTemperature.value), 1) or nil,
                    rpm       = motor and round(num(call(motor, "getLastRealMotorRpm")) or num(call(motor, "getLastMotorRpm")) or 0) or nil,
                    maxRpm    = motor and round(num(call(motor, "getMaxRpm"))) or nil,
                    powerKw   = motor and round(num(motor.peakMotorPower), 1) or nil, -- kW (S416 = 309)
                    torqueNm  = motor and num(motor.peakMotorTorque) and round(motor.peakMotorTorque * 1000) or nil, -- engine value is kN.m (S416: 1.8 -> 1800 Nm)
                }
            end

            result[#result + 1] = entry
        end
    end
    return result
end

-- ---------------------------------------------------------------------------
-- Section: storage (silos, extensions, bunker silos, object storages, manure heaps,
--          loose pallets and bales)
-- ---------------------------------------------------------------------------

-- Storages with per-fill-type capacities (<capacity fillType=".." capacity=".."/>) keep a default `capacity`
-- (100000) that does not describe them: use the largest per-type capacity instead.
local function capacityOf(st)
    if st == nil then return 0 end
    if type(st.capacities) == "table" then
        local m = 0
        for _, c in pairs(st.capacities) do if type(c) == "number" and c > m then m = c end end
        if m > 0 then return m end
    end
    if type(st.capacity) == "number" then return st.capacity end
    return 0
end

local function contentsOf(storage)
    local c = arr()
    if storage == nil or type(storage.fillLevels) ~= "table" then return c end
    for idx, level in pairs(storage.fillLevels) do
        if type(level) == "number" and level > 0 then
            local cap = type(storage.capacities) == "table" and storage.capacities[idx] or nil
            c[#c + 1] = { fillType = fillTypeName(idx), title = fillTypeTitle(idx), level = round(level), capacity = type(cap) == "number" and round(cap) or nil }
        end
    end
    table.sort(c, function(a, b) return a.fillType < b.fillType end)
    return c
end

local function bunkerState(bs)
    if BunkerSilo == nil then return nil end
    if bs.state == BunkerSilo.STATE_FILL then return "FILL" end
    if bs.state == BunkerSilo.STATE_CLOSED then return "CLOSED" end
    if bs.state == BunkerSilo.STATE_DRAIN then return "DRAIN" end
    if bs.state == BunkerSilo.STATE_FERMENTED then return "FERMENTED" end
    return tostring(bs.state)
end

local function objectStorageContents(p)
    local spec = p.spec_objectStorage
    local contents = arr()
    local total = 0
    for _, info in ipairs(spec.objectInfos or {}) do
        local ftIdx, level, count = nil, 0, 0
        for _, obj in ipairs(info.objects or {}) do
            local a = obj.baleAttributes or obj.palletAttributes
            local ft, lv
            if a ~= nil then
                ft, lv = a.fillType, a.fillLevel
            elseif obj.baleObject ~= nil then
                ft, lv = obj.baleObject.fillType, obj.baleObject.fillLevel
            end
            if ft ~= nil and lv ~= nil and lv > 0 then
                ftIdx = ftIdx or ft
                level = level + lv
                count = count + 1
            end
        end
        if count > 0 and ftIdx ~= nil then
            contents[#contents + 1] = { fillType = fillTypeName(ftIdx), title = fillTypeTitle(ftIdx), level = round(level), count = count }
            total = total + count
        end
    end
    return contents, total
end

function FarmExport:collectStorage()
    local farmId = myFarmId()
    local ps = g_currentMission.placeableSystem
    local silos = arr()
    local mine = function(o) return o.ownerFarmId == farmId end

    if ps ~= nil then
        for _, p in ipairs(ps.placeables) do
            if p.spec_silo ~= nil and mine(p) and p.spec_silo.storages ~= nil then
                for _, st in ipairs(p.spec_silo.storages) do
                    silos[#silos + 1] = {
                        id = uidOf(p), name = nameOf(p), kind = "silo",
                        capacity = round(capacityOf(st)), contents = contentsOf(st),
                    }
                end
            end
            if p.spec_siloExtension ~= nil and mine(p) and p.spec_siloExtension.storage ~= nil then
                local st = p.spec_siloExtension.storage
                silos[#silos + 1] = {
                    id = uidOf(p), name = nameOf(p), kind = "siloExtension",
                    capacity = round(capacityOf(st)), contents = contentsOf(st),
                }
            end
            if p.spec_bunkerSilo ~= nil and mine(p) and p.spec_bunkerSilo.bunkerSilo ~= nil then
                local bs = p.spec_bunkerSilo.bunkerSilo
                local ft = bs.inputFillType
                if bs.state == BunkerSilo.STATE_DRAIN or bs.state == BunkerSilo.STATE_FERMENTED then
                    ft = bs.outputFillType
                end
                local contents = arr()
                if (bs.fillLevel or 0) > 0 then
                    contents[1] = { fillType = fillTypeName(ft), title = fillTypeTitle(ft), level = round(bs.fillLevel) }
                end
                silos[#silos + 1] = {
                    id = uidOf(p), name = nameOf(p), kind = "bunkerSilo",
                    state = bunkerState(bs),
                    compactedPct = num(bs.compactedPercent),
                    fermentingPct = num(bs.fermentingPercent) and round(bs.fermentingPercent * 100, 1) or nil,
                    contents = contents,
                }
            end
            if p.spec_manureHeap ~= nil and mine(p) and p.spec_manureHeap.manureHeap ~= nil then
                local mh = p.spec_manureHeap.manureHeap
                silos[#silos + 1] = {
                    id = uidOf(p), name = nameOf(p), kind = "manureHeap",
                    capacity = round(capacityOf(mh)), contents = contentsOf(mh),
                }
            end
            if p.spec_objectStorage ~= nil and (mine(p) or p.ownerFarmId == 0) then
                local contents, total = objectStorageContents(p)
                silos[#silos + 1] = {
                    id = uidOf(p), name = nameOf(p), kind = "objectStorage",
                    capacity = num(p.spec_objectStorage.capacity), stored = total, contents = contents,
                }
            end
        end
    end

    -- loose pallets (vehicles flagged isPallet) and bales lying around, grouped per fill type
    local pallets, bales = {}, {}
    local vs = g_currentMission.vehicleSystem
    if vs ~= nil then
        for _, v in pairs(vs.vehicles) do
            if isPallet(v) and ownedBy(v, farmId) and v.spec_fillUnit ~= nil and v.spec_fillUnit.fillUnits ~= nil then
                local fu = v.spec_fillUnit.fillUnits[1]
                if fu ~= nil and (fu.fillLevel or 0) > 0 then
                    local g = pallets[fu.fillType]
                    if g == nil then g = { count = 0, level = 0, fermenting = 0 }; pallets[fu.fillType] = g end
                    g.count = g.count + 1
                    g.level = g.level + fu.fillLevel
                end
            end
        end
    end
    local itemSystem = g_currentMission.itemSystem
    if itemSystem ~= nil then
        for _, item in ipairs(itemSystem.itemsToSave or {}) do
            local b = item.item
            if b ~= nil and Bale ~= nil and b.isa ~= nil and b:isa(Bale) and (b.ownerFarmId == farmId or b.ownerFarmId == 0) then
                local g = bales[b.fillType]
                if g == nil then g = { count = 0, level = 0, fermenting = 0 }; bales[b.fillType] = g end
                g.count = g.count + 1
                g.level = g.level + (b.fillLevel or 0)
                if call(b, "getIsFermenting") == true then g.fermenting = g.fermenting + 1 end
            end
        end
    end
    local function groups(t)
        local a = arr()
        for ft, g in pairs(t) do
            a[#a + 1] = { fillType = fillTypeName(ft), title = fillTypeTitle(ft), count = g.count, level = round(g.level), fermenting = g.fermenting }
        end
        table.sort(a, function(x, y) return x.fillType < y.fillType end)
        return a
    end
    return { silos = silos, pallets = groups(pallets), bales = groups(bales) }
end

-- ---------------------------------------------------------------------------
-- Section: productions
-- ---------------------------------------------------------------------------

local function prodStatusName(status)
    if ProductionPoint == nil or ProductionPoint.PROD_STATUS == nil then return tostring(status) end
    local P = ProductionPoint.PROD_STATUS
    if status == P.RUNNING then return "running" end
    if status == P.INACTIVE then return "inactive" end
    -- enabled but not producing: the engine says why (no ingredient for one cycle / no room for the output)
    if P.MISSING_INPUTS ~= nil and status == P.MISSING_INPUTS then return "missing_inputs" end
    if P.NO_OUTPUT_SPACE ~= nil and status == P.NO_OUTPUT_SPACE then return "no_output_space" end
    return "stopped"
end

function FarmExport:collectProductions()
    local result = arr()
    local farmId = myFarmId()
    local ps = g_currentMission.placeableSystem
    if ps == nil then return result end

    for _, p in ipairs(ps.placeables) do
        local spec = p.spec_productionPoint
        if spec ~= nil and spec.productionPoint ~= nil and p.ownerFarmId == farmId then
            local pp = spec.productionPoint
            local P = ProductionPoint and ProductionPoint.PROD_STATUS

            -- fill types consumed / produced by chains that are not inactive
            local needIn, needOut = {}, {}
            local chains = arr()
            for _, prod in ipairs(pp.productions or {}) do
                local ins, outs = arr(), arr()
                local live = P ~= nil and prod.status ~= P.INACTIVE
                for _, i in ipairs(prod.inputs or {}) do
                    if i.type ~= nil then
                        ins[#ins + 1] = { fillType = fillTypeName(i.type), title = fillTypeTitle(i.type), amountPerCycle = i.amount }
                        if live then needIn[i.type] = true end
                    end
                end
                for _, o in ipairs(prod.outputs or {}) do
                    if o.type ~= nil then
                        outs[#outs + 1] = { fillType = fillTypeName(o.type), title = fillTypeTitle(o.type), amountPerCycle = o.amount }
                        if live then needOut[o.type] = true end
                    end
                end
                chains[#chains + 1] = {
                    id = prod.id, name = prod.name,
                    status = prodStatusName(prod.status),
                    statusRaw = num(prod.status),
                    -- `active` = running right now; `enabled` = switched on by the player (anything but INACTIVE), running or not
                    enabled = P ~= nil and prod.status ~= P.INACTIVE,
                    active = P ~= nil and prod.status == P.RUNNING,
                    cyclesPerMonth = num(prod.cyclesPerMonth),
                    cyclesPerHour = num(prod.cyclesPerHour),
                    costsPerActiveHour = num(prod.costsPerActiveHour),
                    inputs = ins, outputs = outs,
                }
            end

            local inputs = arr()
            for ftId in pairs(pp.inputFillTypeIds or {}) do
                local level, cap = call(pp, "getFillLevel", ftId) or 0, call(pp, "getCapacity", ftId) or 0
                if level > 0 or cap > 0 or needIn[ftId] then
                    inputs[#inputs + 1] = {
                        fillType = fillTypeName(ftId), title = fillTypeTitle(ftId),
                        level = round(level), capacity = round(cap), needed = needIn[ftId] == true,
                    }
                end
            end
            local outputs = arr()
            for _, ftId in ipairs(pp.outputFillTypeIdsArray or {}) do
                local level, cap = call(pp, "getFillLevel", ftId) or 0, call(pp, "getCapacity", ftId) or 0
                local mode = "keep"
                local m = call(pp, "getOutputDistributionMode", ftId)
                if ProductionPoint ~= nil and ProductionPoint.OUTPUT_MODE ~= nil then
                    if m == ProductionPoint.OUTPUT_MODE.DIRECT_SELL then mode = "sell"
                    elseif m == ProductionPoint.OUTPUT_MODE.AUTO_DELIVER then mode = "deliver" end
                end
                if level > 0 or cap > 0 or needOut[ftId] then
                    outputs[#outputs + 1] = {
                        fillType = fillTypeName(ftId), title = fillTypeTitle(ftId),
                        level = round(level), capacity = round(cap), mode = mode, needed = needOut[ftId] == true,
                    }
                end
            end

            result[#result + 1] = {
                id = uidOf(p), name = nameOf(p), ppName = call(pp, "getName"),
                active = (pp.activeProductions ~= nil and #pp.activeProductions > 0) or false,
                -- true (engine default): each enabled chain runs at 1/N of its cyclesPerHour (N = enabled chains)
                sharedThroughput = pp.sharedThroughputCapacity ~= false,
                enabledChains = pp.activeProductions ~= nil and #pp.activeProductions or 0,
                costToClaim = num(pp.productionCostsToClaim) and round(pp.productionCostsToClaim, 2) or nil,
                chains = chains, inputs = inputs, outputs = outputs,
            }
        end
    end
    return result
end

-- ---------------------------------------------------------------------------
-- Section: husbandries (animals)
-- ---------------------------------------------------------------------------

local function animalTypeName(p)
    local idx = call(p, "getAnimalTypeIndex")
    if idx == nil then return nil, nil end
    local name
    local sys = g_currentMission.animalSystem
    if sys ~= nil then
        local t = call(sys, "getTypeByIndex", idx)
        if type(t) == "table" then name = t.name end
    end
    return name or enumName(AnimalType, idx, "AnimalType") or tostring(idx), idx
end

local function subTypeName(subTypeIndex)
    if subTypeIndex == nil then return nil end
    local sys = g_currentMission.animalSystem
    local st = call(sys, "getSubTypeByIndex", subTypeIndex)
    if type(st) == "table" then return st.name end
    return nil
end

local function husbandryLevel(p, ftName)
    if p.getHusbandryCapacity == nil then return nil end
    local ft = g_fillTypeManager:getFillTypeByName(ftName)
    if ft == nil then return nil end
    local cap = call(p, "getHusbandryCapacity", ft.index)
    if cap == nil or cap <= 0 then return nil end
    return { level = round(call(p, "getHusbandryFillLevel", ft.index) or 0), capacity = round(cap) }
end

local function clusterEntry(c)
    local infos = {}
    call(c, "addInfos", infos)
    local sub = call(c, "getSubTypeIndex") or c.subTypeIndex
    local fields = scalarFields(c, 40)
    fields.id = nil; fields.subTypeIndex = nil; fields.numAnimals = nil; fields.health = nil; fields.age = nil
    fields.isDirty = nil; fields.maxNumAnimals = nil
    for k in pairs(fields) do
        if k:sub(1, 3) == "afc" then fields[k] = nil end -- mod-added fields (not native)
    end
    return {
        id        = c.id,
        name      = call(c, "getName"),
        subType   = subTypeName(sub),
        subTypeIndex = sub,
        animals   = call(c, "getNumAnimals") or c.numAnimals,
        age       = call(c, "getAge") or c.age,   -- months
        health    = round(num(c.health), 1),
        sellPrice = moneyOf(call(c, "getSellPrice")),
        dirt      = moneyOf(call(c, "getDirtFactor"), 3),
        infos     = infoRows(infos),
        fields    = fields, -- raw engine fields of the cluster (reproduction, pregnancy, ...); layout checked via probe.json
    }
end

function FarmExport:collectHusbandries()
    local result = arr()
    local farmId = myFarmId()
    local ps = g_currentMission.placeableSystem
    if ps == nil then return result end

    for _, p in ipairs(ps.placeables) do
        if p.spec_husbandry ~= nil and p.ownerFarmId == farmId then
            local spec = p.spec_husbandryAnimals
            local typeName, typeIdx = animalTypeName(p)

            local clusters = arr()
            local nAnimals, hSum, hN = 0, 0, 0
            local cs = spec and spec.clusterSystem
            if cs ~= nil then
                local list = call(cs, "getClusters")
                for _, c in pairs(list or {}) do
                    local e = clusterEntry(c)
                    nAnimals = nAnimals + (e.animals or 0)
                    if e.health then hSum = hSum + e.health; hN = hN + 1 end
                    if #clusters < 40 then clusters[#clusters + 1] = e end
                end
            end

            -- outputs / storage levels the husbandry exposes (milk, manure, eggs, wool, ...)
            local outputs = arr()
            if p.getHusbandryCapacity ~= nil and g_fillTypeManager ~= nil then
                for _, ft in ipairs(g_fillTypeManager.fillTypes or {}) do
                    if ft ~= nil and ft.index ~= nil and ft.name ~= "STRAW" and ft.name ~= "WATER" then
                        local cap = call(p, "getHusbandryCapacity", ft.index)
                        if cap ~= nil and cap > 0 then
                            outputs[#outputs + 1] = {
                                fillType = ft.name, title = ft.title or ft.name,
                                level = round(call(p, "getHusbandryFillLevel", ft.index) or 0), capacity = round(cap),
                            }
                        end
                    end
                end
            end

            local gpf, pf = call(p, "getGlobalProductionFactor"), call(p, "getProductionFactor")
            local hx, hz
            if p.rootNode ~= nil then
                local okp, px, _, pz = pcall(getWorldTranslation, p.rootNode)
                if okp then hx, hz = px, pz end
            end
            result[#result + 1] = {
                id = uidOf(p), name = nameOf(p),
                x = hx and round(hx, 1) or nil, z = hz and round(hz, 1) or nil,
                hasMeadow = p.spec_husbandryMeadow ~= nil, -- pasture (animals graze on a field-like meadow)
                animalType = typeName, animalTypeIndex = typeIdx,
                animals = call(p, "getNumOfAnimals") or nAnimals,
                maxAnimals = call(p, "getMaxNumOfAnimals") or (spec and spec.maxNumOfAnimals) or 0,
                health = hN > 0 and round(hSum / hN, 1) or nil,
                productivity = (gpf ~= nil and pf ~= nil) and round(gpf * pf * 100, 1) or nil,
                foodTotal = num(call(p, "getTotalFood")),
                foodCapacity = num(call(p, "getFoodCapacity")),
                food = infoRows(call(p, "getFoodInfos")),
                conditions = infoRows(call(p, "getConditionInfos")),
                water = husbandryLevel(p, "WATER"),
                straw = husbandryLevel(p, "STRAW"),
                outputs = outputs,
                clusters = clusters,
            }
        end
    end
    return result
end

-- ---------------------------------------------------------------------------
-- Section: fields (owned fields: crop, growth, soil layers; several sample points)
-- ---------------------------------------------------------------------------

local function polygonOf(field)
    local p = field.densityMapPolygon
    if type(p) == "table" and type(p.pointsX) == "table" and type(p.pointsZ) == "table" and #p.pointsX >= 3 then
        return p.pointsX, p.pointsZ
    end
    return nil
end

local function insidePolygon(px, pz, xs, zs)
    local inside = false
    local j = #xs
    for i = 1, #xs do
        if ((zs[i] > pz) ~= (zs[j] > pz)) and (px < (xs[j] - xs[i]) * (pz - zs[i]) / (zs[j] - zs[i]) + xs[i]) then
            inside = not inside
        end
        j = i
    end
    return inside
end

local function samplePoints(field, cx, cz)
    local pts = { { cx, cz } }
    local xs, zs = polygonOf(field)
    if xs ~= nil then
        local minX, maxX, minZ, maxZ = math.huge, -math.huge, math.huge, -math.huge
        for i = 1, #xs do
            minX = math.min(minX, xs[i]); maxX = math.max(maxX, xs[i])
            minZ = math.min(minZ, zs[i]); maxZ = math.max(maxZ, zs[i])
        end
        local n = 5
        for ix = 1, n do
            for iz = 1, n do
                local x = minX + (maxX - minX) * (ix - 0.5) / n
                local z = minZ + (maxZ - minZ) * (iz - 0.5) / n
                if #pts < FarmExport.maxSamples and insidePolygon(x, z, xs, zs) then
                    pts[#pts + 1] = { x, z }
                end
            end
        end
    end
    return pts
end

local function modeOf(counts)
    local best, bestN = nil, 0
    for k, n in pairs(counts) do
        if n > bestN then best, bestN = k, n end
    end
    return best, bestN
end

local SOIL_KEYS = {
    spray = "sprayLevel", lime = "limeLevel", plow = "plowLevel", mulch = "stubbleShredLevel",
    roller = "rollerLevel", weed = "weedState", stone = "stoneLevel", water = "waterLevel",
}

-- ---------------------------------------------------------------------------
-- Precision Farming (optional). Its globals live in PF's own mod environment and
-- are often NOT visible from other mods, so several routes are tried and the one
-- that worked is reported in rules.json (pf.source). Nothing here runs without PF.
-- Per-position read methods are guessed from PF's HUD code (getNitrogenValueFromInternalValue,
-- getPhValueFromInternalValue, getMinMaxValue); the names that really answered are
-- reported in rules.json (pf.api) and the full method lists are in probe.json.
-- ---------------------------------------------------------------------------

local PF_READ = {
    nitrogen = { { "getNitrogenValueAtWorldPos", false }, { "getLevelAtWorldPos", true }, { "getValueAtWorldPos", true } },
    ph       = { { "getPhValueAtWorldPos", false }, { "getLevelAtWorldPos", true }, { "getValueAtWorldPos", true } },
    soil     = { { "getTypeIndexAtWorldPos", false }, { "getSoilTypeAtWorldPos", false }, { "getLevelAtWorldPos", false } },
}
local PF_CONVERT = { nitrogen = "getNitrogenValueFromInternalValue", ph = "getPhValueFromInternalValue" }

local function looksLikePF(o)
    return type(o) == "table" and (o.nitrogenMap ~= nil or o.pHMap ~= nil or o.soilMap ~= nil)
end

function FarmExport.findPF()
    local c = FarmExport.pf
    if c ~= nil and c.obj ~= nil then return c.obj, c.source end
    c = c or { tries = 0 }
    FarmExport.pf = c
    if c.tries >= 6 then return nil end -- give up after a few attempts (vehicles load late)
    c.tries = c.tries + 1

    local function found(o, source) c.obj, c.source = o, source; return o, source end
    local okG, g = pcall(function() return g_precisionFarming end)
    if okG and looksLikePF(g) then return found(g, "g_precisionFarming") end
    local mission = g_currentMission
    if mission ~= nil and looksLikePF(mission.precisionFarming) then return found(mission.precisionFarming, "mission.precisionFarming") end
    -- mod environments: _G[<modName>].g_precisionFarming
    if g_modManager ~= nil then
        for _, mod in ipairs(call(g_modManager, "getMods") or g_modManager.mods or {}) do
            local n = mod.modName
            if type(n) == "string" and n:lower():find("precisionfarming", 1, true) then
                local okE, env = pcall(function() return _G[n] end)
                if okE and type(env) == "table" then
                    if looksLikePF(env.g_precisionFarming) then return found(env.g_precisionFarming, "_G." .. n .. ".g_precisionFarming") end
                    if looksLikePF(env) then return found(env, "_G." .. n) end
                end
            end
        end
    end
    -- last resort: the maps are reachable from any vehicle that carries PF's extendedSprayer specialization
    for _, v in pairs((mission and mission.vehicleSystem or {}).vehicles or {}) do
        for k, spec in pairs(v) do
            if type(k) == "string" and k:lower():find("precisionfarming", 1, true) and looksLikePF(spec) then
                return found({ nitrogenMap = spec.nitrogenMap, pHMap = spec.pHMap, soilMap = spec.soilMap },
                    "vehicle." .. k)
            end
        end
    end
    return nil
end

-- read one value at a world position, trying the candidate method names; returns value, methodName
local function pfRead(pf, kind, mapKey, x, z)
    local map = pf and pf[mapKey]
    if map == nil then return nil end
    FarmExport.pfApi = FarmExport.pfApi or {}
    local known = FarmExport.pfApi[kind]
    local list = known and { known } or PF_READ[kind]
    for _, cand in ipairs(list) do
        local v = call(map, cand[1], x, z)
        if num(v) ~= nil then
            if cand[2] and PF_CONVERT[kind] then
                local cv = call(map, PF_CONVERT[kind], v)
                if num(cv) ~= nil then v = cv end
            end
            FarmExport.pfApi[kind] = cand
            return num(v)
        end
    end
    return nil
end

-- Precision Farming yield map and seeding-rate map. The yield map has no position reader in PF's classes, so it is read raw:
-- getBitVectorMapPoint(map.bitVectorMap, px, pz, firstChannel, numChannels) with the pixel of the world position
-- px = floor((x + T/2) * sizeX / T), pz = floor((z + T/2) * sizeY / T), T = mission.terrainSize.
-- Checked in game on 30 fields: this conversion gives exactly the nitrogen value that PF's own getLevelAtWorldPos returns (140 of 150 points;
-- the 10 others are the 2 fields outside PF's coverage, where PF's reader answers 0).
-- Yield value v = 1..31 means 50 % + 2.5 % * (v - 1) of the expected yield (125 % at 31), 0 = no harvest recorded there.
-- Seeding rate: getSeedRateAtWorldPosition(x, z) = 1 low / 2 standard / 3 high, 0 = none recorded.
local function pfRaw(map, x, z, nch)
    if type(getBitVectorMapPoint) ~= "function" or type(map) ~= "table" or map.bitVectorMap == nil then return nil end
    local T = g_currentMission and num(g_currentMission.terrainSize)
    if T == nil or T <= 0 then return nil end
    local sx, sy = num(map.sizeX) or 1024, num(map.sizeY) or 1024
    local px = math.floor((x + T / 2) * sx / T)
    local pz = math.floor((z + T / 2) * sy / T)
    return num(safe(getBitVectorMapPoint, map.bitVectorMap, px, pz, 0, nch))
end

local function pfYieldPct(pf, x, z)
    local v = pfRaw(pf and pf.yieldMap, x, z, 5)
    if v == nil or v < 1 then return nil end
    return 50 + 2.5 * (v - 1)
end

local function pfSeedRate(pf, x, z)
    local sm = pf and pf.seedRateMap
    local v = num(call(sm, "getSeedRateAtWorldPosition", x, z))
    if v == nil then v = pfRaw(sm, x, z, 2) end
    if v == nil or v < 1 then return nil end
    return v
end

FarmExport.pfSampled  = {}   -- farmlandId -> share (0..1) of the farmland analysed (PF)
FarmExport.pfSampledT = {}   -- farmlandId -> time (s) of the last refresh

-- getFarmlandSampleState costs ~115 ms per farmland in game (3.5 s for 30 in one pass = visible freeze). So:
--  * reads happen while a GUI/menu is open (up to 2 farmlands per call, the player is not looking at the 3D view);
--  * with no menu open, nothing is read, except one farmland every 30 s once 10 min of play passed without any cached value;
--  * stalest first, never-read first: 120 s when not fully analysed, 900 s when it is (>= 0.99).
-- Returns nil on purpose: nothing is written, collectFields reads the cache (`sampled` is absent until read).
local function menuIsOpen()
    local ok, v = pcall(function() return g_gui ~= nil and g_gui:getIsGuiVisible() end)
    return ok and v == true
end

function FarmExport:collectPfSampled()
    local pf = FarmExport.findPF()
    if pf == nil or pf.coverMap == nil or g_farmlandManager == nil then return nil end
    local now = FarmExport.now() or 0
    local force = FarmExport.pfForceAll == true
    local menu = menuIsOpen() or force
    if not menu then
        FarmExport.pfIdleT = (FarmExport.pfIdleT or 0) + 2
        if next(FarmExport.pfSampled) ~= nil or FarmExport.pfIdleT < 600 or (now - (FarmExport.pfLastForced or -1e9)) < 30 then return nil end
        FarmExport.pfLastForced = now
    end
    local farmId = myFarmId()
    local due = {}
    for _, fl in pairs(g_farmlandManager.farmlands or {}) do
        if fl.farmId == farmId and (fl.field ~= nil or (g_fieldManager ~= nil and g_fieldManager.farmlandIdFieldMapping ~= nil and g_fieldManager.farmlandIdFieldMapping[fl.id] ~= nil)) then
            local t = FarmExport.pfSampledT[fl.id]
            local age = (t == nil) and math.huge or (now - t)
            local ttl = force and math.huge or (((FarmExport.pfSampled[fl.id] or 0) >= 0.99) and 900 or 120)
            if age >= ttl then due[#due + 1] = { fl = fl, age = age } end
        end
    end
    table.sort(due, function(a, b) return a.age > b.age end)
    for k = 1, (force and #due) or math.min(menu and 2 or 1, #due) do
        local fl = due[k].fl
        local t0 = FarmExport.now()
        FarmExport.pfSampled[fl.id] = num(call(pf.coverMap, "getFarmlandSampleState", fl.id))
        FarmExport.pfSampledT[fl.id] = now
        local t1 = FarmExport.now()
        if t0 ~= nil and t1 ~= nil then
            local ms = round((t1 - t0) * 1000, 2)
            local tm = FarmExport.timing.pfsampled
            if tm == nil then tm = { last = 0, max = 0, runs = 0 }; FarmExport.timing.pfsampled = tm end
            tm.last = ms; tm.max = math.max(tm.max, ms); tm.runs = tm.runs + 1
        end
    end
    return nil
end

function FarmExport:collectFields()
    local result = arr()
    local pf = FarmExport.findPF()
    local farmId = myFarmId()
    if g_farmlandManager == nil then return result end
    local fs = (FieldState ~= nil) and FieldState.new() or nil

    for _, fl in pairs(g_farmlandManager.farmlands or {}) do
        local field = fl.field
        if field == nil and g_fieldManager ~= nil and g_fieldManager.farmlandIdFieldMapping ~= nil then
            field = g_fieldManager.farmlandIdFieldMapping[fl.id]
        end
        if field ~= nil and fl.farmId == farmId then
            local cx, cz = call(field, "getCenterOfFieldWorldPosition")
            local entry = {
                id = fl.name or tostring(fl.id),
                farmlandId = fl.id,
                areaHa = round(fl.areaInHa or field.areaHa or 0, 2),
                fieldAreaHa = round(field.areaHa or 0, 2),
                x = cx and round(cx, 1) or nil, z = cz and round(cz, 1) or nil,
            }
            if cx ~= nil and fs ~= nil then
                local pts = samplePoints(field, cx, cz)
                local fruit, growth = {}, {}
                local soil, soilN = {}, 0
                local sprayType, ground = {}, {}
                local weedCounts = {}   -- weed map state -> number of sample points (states are labels, not levels: never average them)
                for k in pairs(SOIL_KEYS) do soil[k] = 0 end
                local samples = {}
                local pfN, pfNn, pfPh, pfPhn, pfSoil = 0, 0, 0, 0, {}
                local pfY, pfYn, pfSeed = 0, 0, {}
                for _, pt in ipairs(pts) do
                    local ok = pcall(function() fs:update(pt[1], pt[2]) end)
                    if ok and fs.isValid ~= false then
                        soilN = soilN + 1
                        if pf ~= nil then
                            local nv = pfRead(pf, "nitrogen", "nitrogenMap", pt[1], pt[2])
                            if nv ~= nil then pfN = pfN + nv; pfNn = pfNn + 1 end
                            local pv = pfRead(pf, "ph", "pHMap", pt[1], pt[2])
                            if pv ~= nil then pfPh = pfPh + pv; pfPhn = pfPhn + 1 end
                            local sv = pfRead(pf, "soil", "soilMap", pt[1], pt[2])
                            if sv ~= nil then pfSoil[sv] = (pfSoil[sv] or 0) + 1 end
                            local yp = pfYieldPct(pf, pt[1], pt[2])
                            if yp ~= nil then pfY = pfY + yp; pfYn = pfYn + 1 end
                            local sr = pfSeedRate(pf, pt[1], pt[2])
                            if sr ~= nil then pfSeed[sr] = (pfSeed[sr] or 0) + 1 end
                        end
                        for k, f in pairs(SOIL_KEYS) do soil[k] = soil[k] + (num(fs[f]) or 0) end
                        local wsv = num(fs.weedState)
                        if wsv ~= nil then weedCounts[wsv] = (weedCounts[wsv] or 0) + 1 end
                        if fs.sprayType then sprayType[fs.sprayType] = (sprayType[fs.sprayType] or 0) + 1 end
                        if fs.groundType then ground[fs.groundType] = (ground[fs.groundType] or 0) + 1 end
                        local ftIdx = fs.fruitTypeIndex
                        if ftIdx ~= nil and ftIdx > 0 and ftIdx ~= (FruitType and FruitType.UNKNOWN or 0) then
                            fruit[ftIdx] = (fruit[ftIdx] or 0) + 1
                            samples[#samples + 1] = { ft = ftIdx, gs = fs.growthState or 0 }
                        end
                    end
                end

                local ftIdx = modeOf(fruit)
                if ftIdx ~= nil then
                    local ft = g_fruitTypeManager:getFruitTypeByIndex(ftIdx)
                    if ft ~= nil then
                        local nCrop, nReady, nWithered, nCut = 0, 0, 0, 0
                        for _, s in ipairs(samples) do
                            if s.ft == ftIdx then
                                nCrop = nCrop + 1
                                growth[s.gs] = (growth[s.gs] or 0) + 1
                                if safe(ft.getIsHarvestReady, ft, s.gs) then nReady = nReady + 1 end
                                if safe(ft.getIsWithered, ft, s.gs) then nWithered = nWithered + 1 end
                                if safe(ft.getIsCut, ft, s.gs) then nCut = nCut + 1 end
                            end
                        end
                        entry.crop         = ft.name
                        entry.cropTitle    = ft.fillType and ft.fillType.title or ft.name
                        entry.growthState  = modeOf(growth) or 0
                        entry.maxState     = ft.numGrowthStates
                        entry.minHarvestState = num(ft.minHarvestingGrowthState)
                        entry.maxHarvestState = num(ft.maxHarvestingGrowthState)
                        entry.literPerSqm  = num(ft.literPerSqm)
                        -- engine flag (<seeding plantsWeed="..."/> of the crop): false = this crop never plants weeds (e.g. the map's fieldGrass)
                        entry.plantsWeed   = ft.plantsWeed ~= false
                        entry.harvestReady = nCrop > 0 and nReady * 2 >= nCrop
                        entry.withered     = nCrop > 0 and nWithered * 2 >= nCrop
                        entry.cut          = nCrop > 0 and nCut * 2 >= nCrop
                        entry.readyPct     = nCrop > 0 and round(nReady / nCrop * 100) or 0
                        entry.cropPct      = soilN > 0 and round(nCrop / soilN * 100) or 0
                    end
                end

                if soilN > 0 then
                    local out = {}
                    for k, v in pairs(soil) do out[k] = round(v / soilN, 2) end
                    entry.soil = out
                    local spt = modeOf(sprayType)
                    entry.sprayType = spt
                    entry.sprayTypeName = enumName(FieldSprayType, spt, "FieldSprayType") or enumName(SprayType, spt, "SprayType")
                    local gt = modeOf(ground)
                    entry.groundType = enumName(FieldGroundType, gt, "FieldGroundType") or gt
                    entry.samples = soilN
                    -- weed states (maps_weed.xml): 0 none, 1-2 emerging, 3 small, 4 medium, 5 large, 6 weakened by the weeder,
                    -- 7/8/9 = withered small/medium/large after an herbicide pass. Counts per state 0..15 (index 1 = state 0).
                    local wl = arr()
                    for st = 0, 15 do wl[#wl + 1] = weedCounts[st] or 0 end
                    entry.weedStates = wl
                    if pf ~= nil and (pfNn > 0 or pfPhn > 0 or next(pfSoil) ~= nil or pfYn > 0 or next(pfSeed) ~= nil) then
                        -- Precision Farming: mean nitrogen (kg/ha) and pH over the sample points, dominant soil type
                        entry.pf = {
                            nitrogen = pfNn > 0 and round(pfN / pfNn, 1) or nil,
                            ph = pfPhn > 0 and round(pfPh / pfPhn, 2) or nil,
                            soilType = modeOf(pfSoil),
                            -- relative yield of the last harvest (mean over the sample points that have one, % of the expected yield, 50..125)
                            -- and the share (0..1) of the points that have one; seeding rate used (1 low, 2 standard, 3 high)
                            yield = pfYn > 0 and round(pfY / pfYn, 1) or nil,
                            yieldShare = soilN > 0 and round(pfYn / soilN, 2) or nil,
                            seedRate = modeOf(pfSeed),
                            -- share (0..1) of the farmland analysed by soil samples; PF hides N/pH/soil type until analysed.
                            -- Source: pfModule.coverMap:getFarmlandSampleState (used by PF's own environmental score).
                            sampled = FarmExport.pfSampled[fl.id],
                        }
                    end
                end
            end
            result[#result + 1] = entry
        end
    end
    table.sort(result, function(a, b)
        return (tonumber(a.id) or 1e9) < (tonumber(b.id) or 1e9)
    end)
    return result
end

-- ---------------------------------------------------------------------------
-- Section: market (selling stations, prices, trends; per fill type seasonal factors)
-- ---------------------------------------------------------------------------

local function trendName(station, ftIdx)
    local t = call(station, "getCurrentPricingTrend", ftIdx)
    if t == nil or SellingStation == nil or Utils == nil then return nil end
    if Utils.isBitSet(t, SellingStation.PRICE_GREAT_DEMAND) then return "GREAT_DEMAND" end
    if Utils.isBitSet(t, SellingStation.PRICE_CLIMBING) then return "CLIMBING" end
    if Utils.isBitSet(t, SellingStation.PRICE_FALLING) then return "FALLING" end
    return "STABLE"
end

function FarmExport:collectMarket()
    local d = { stations = arr(), fillTypes = arr() }
    d.priceMultiplier = EconomyManager and safe(EconomyManager.getPriceMultiplier) or nil

    local best = {}
    local ss = g_currentMission.storageSystem
    if ss ~= nil then
        for _, st in pairs(call(ss, "getUnloadingStations") or {}) do
            local isSelling = (SellingStation ~= nil and st.isa ~= nil and st:isa(SellingStation)) or st.isSellingPoint == true
            if isSelling and not st.hideFromPricesMenu and type(st.acceptedFillTypes) == "table" then
                local list = arr()
                local stName = call(st, "getName") or nameOf(st.owningPlaceable)
                for ftIdx, ok in pairs(st.acceptedFillTypes) do
                    if ok then
                        local price = call(st, "getEffectiveFillTypePrice", ftIdx)
                        if num(price) ~= nil then
                            price = round(price, 4)
                            list[#list + 1] = { fillType = fillTypeName(ftIdx), price = price, trend = trendName(st, ftIdx) }
                            if best[ftIdx] == nil or price > best[ftIdx].price then
                                best[ftIdx] = { price = price, station = stName }
                            end
                        end
                    end
                end
                table.sort(list, function(a, b) return a.fillType < b.fillType end)
                d.stations[#d.stations + 1] = {
                    name = stName,
                    placeable = st.owningPlaceable and uidOf(st.owningPlaceable) or nil,
                    fillTypes = list,
                }
            end
        end
    end
    table.sort(d.stations, function(a, b) return tostring(a.name) < tostring(b.name) end)

    -- per fill type: base price, seasonal factors (12 periods), best current price over all stations
    for idx, b in pairs(best) do
        local ft = g_fillTypeManager:getFillTypeByIndex(idx)
        local factors
        if ft ~= nil and type(ft.economy) == "table" and type(ft.economy.factors) == "table" then
            factors = arr()
            for per = 1, 12 do factors[per] = round(num(ft.economy.factors[per]) or 1, 3) end
        end
        d.fillTypes[#d.fillTypes + 1] = {
            fillType = fillTypeName(idx), title = fillTypeTitle(idx),
            basePrice = ft and round(num(ft.pricePerLiter), 4) or nil,
            bestPrice = b.price, bestStation = b.station,
            seasonFactors = factors,
        }
    end
    table.sort(d.fillTypes, function(a, b) return a.fillType < b.fillType end)

    -- great demands (vanilla EconomyManager, fields seen in the source of FS25_GreatDemandNotification: sellStation, fillTypeIndex,
    -- demandMultiplier, demandDuration, isRunning). The list name `greatDemands` is NOT confirmed in game: every plain number /
    -- boolean field of an entry is exported as it is so the real shape can be read in market.json; an absent list is not an error.
    d.greatDemands = arr()
    local em = g_currentMission.economyManager or g_economyManager
    local list = em and type(em.greatDemands) == "table" and em.greatDemands or nil
    d.greatDemandsListFound = list ~= nil
    for _, gd in pairs(list or {}) do
        if type(gd) == "table" and gd.sellStation ~= nil and #d.greatDemands < 40 then
            local row = {
                station = call(gd.sellStation, "getName") or nameOf(gd.sellStation.owningPlaceable),
                fillType = gd.fillTypeIndex ~= nil and fillTypeName(gd.fillTypeIndex) or nil,
            }
            for k, v in pairs(gd) do
                if type(k) == "string" and (type(v) == "boolean" or type(v) == "number") and row[k] == nil then
                    row[k] = type(v) == "number" and round(v, 3) or v
                end
            end
            d.greatDemands[#d.greatDemands + 1] = row
        end
    end
    return d
end

-- ---------------------------------------------------------------------------
-- Section: contracts (missions)
-- ---------------------------------------------------------------------------

function FarmExport:collectContracts()
    local result = arr()
    local mm = g_missionManager
    if mm == nil then return result end
    local farmId = myFarmId()
    local list = call(mm, "getMissions") or mm.missions or {}
    for _, m in ipairs(list) do
        if #result >= 100 then break end
        local fieldId = m.farmlandId -- the engine stores the contract field as a farmland id
        if fieldId == nil and type(m.field) == "table" then
            fieldId = (m.field.farmland and m.field.farmland.id) or m.field.fieldId or m.field.name
        end
        result[#result + 1] = {
            id          = call(m, "getUniqueId"),
            type        = call(m, "getMissionTypeName"),
            title       = str(call(m, "getTitle")) or str(m.title),
            status      = m.status,
            inProgress  = call(m, "getIsInProgress") == true,
            finished    = call(m, "getIsFinished") == true,
            mine        = (m.farmId or m.ownerFarmId) == farmId,
            farmId      = m.farmId or m.ownerFarmId,
            reward      = moneyOf(call(m, "getReward")),
            reimbursement = moneyOf(call(m, "getReimbursement")),
            vehicleCosts = moneyOf(call(m, "getVehicleCosts")),             -- cost if the contract vehicles are used
            actualVehicleCosts = moneyOf(call(m, "getActualVehicleCosts")), -- 0 unless the vehicles were spawned
            spawnedVehicles = m.spawnedVehicles == true,
            totalReward = moneyOf(call(m, "getTotalReward")),
            completion  = round((num(call(m, "getCompletion")) or 0) * 100, 1),
            minutesLeft = moneyOf(call(m, "getMinutesLeft")),
            field       = fieldId,
        }
    end
    return result
end

-- ---------------------------------------------------------------------------
-- Section: farmlands (owned and for sale) and placeables (buildings, upkeep, value)
-- ---------------------------------------------------------------------------

-- Static outline of every field on the map: flat [x1,z1,x2,z2,...] in world metres (1 decimal), keyed by farmland id.
-- Written once per session (the app joins ownership/crop data by farmlandId); mapId lets the app discard a stale file from another map.
function FarmExport:collectFieldShapes()
    if FarmExport.shapesDone or g_farmlandManager == nil then return nil end
    local result = arr()
    for _, fl in pairs(g_farmlandManager.farmlands or {}) do
        local field = fl.field
        if field == nil and g_fieldManager ~= nil and g_fieldManager.farmlandIdFieldMapping ~= nil then
            field = g_fieldManager.farmlandIdFieldMapping[fl.id]
        end
        if field ~= nil then
            local xs, zs = polygonOf(field)
            if xs ~= nil then
                local pts = arr()
                for k = 1, #xs do
                    pts[#pts + 1] = round(xs[k], 1)
                    pts[#pts + 1] = round(zs[k], 1)
                end
                local cx, cz = call(field, "getCenterOfFieldWorldPosition")
                result[#result + 1] = {
                    id = fl.name or tostring(fl.id), farmlandId = fl.id,
                    areaHa = round(field.areaHa or fl.areaInHa or 0, 2),
                    x = cx and round(cx, 1) or nil, z = cz and round(cz, 1) or nil,
                    poly = pts,
                }
            end
        end
    end
    if #result == 0 then return nil end -- farmlands/fields not ready yet: no file, retried on the next pass
    table.sort(result, function(a, b) return (a.farmlandId or 0) < (b.farmlandId or 0) end)
    FarmExport.shapesDone = true
    local mi = g_currentMission and g_currentMission.missionInfo
    return { mapId = mi and mi.mapId or nil, fields = result }
end

-- Crop / growth / ground state of the fields the player does NOT own, read a few at a time (the owned ones are in `fields`).
-- Light version of collectFields: up to 9 sample points per field, no soil/PF/weed data.
local function lightFieldState(field, fs)
    local cx, cz = call(field, "getCenterOfFieldWorldPosition")
    if cx == nil then return nil end
    local pts = samplePoints(field, cx, cz)
    local fruit, ground, samples, nValid = {}, {}, {}, 0
    -- same soil levels / weed states as the owned fields (they come from the same FieldState read: no extra cost), for the map's
    -- "soil composition" page, which the game shows for every field of the map
    local soil, sprayType, weedCounts = {}, {}, {}
    for k in pairs(SOIL_KEYS) do soil[k] = 0 end
    for k, pt in ipairs(pts) do
        if k == 1 or (k % 2 == 0 and nValid < 9) then
            local ok = pcall(function() fs:update(pt[1], pt[2]) end)
            if ok and fs.isValid ~= false then
                nValid = nValid + 1
                for sk, f in pairs(SOIL_KEYS) do soil[sk] = soil[sk] + (num(fs[f]) or 0) end
                local wsv = num(fs.weedState)
                if wsv ~= nil then weedCounts[wsv] = (weedCounts[wsv] or 0) + 1 end
                if fs.sprayType then sprayType[fs.sprayType] = (sprayType[fs.sprayType] or 0) + 1 end
                if fs.groundType then ground[fs.groundType] = (ground[fs.groundType] or 0) + 1 end
                local ftIdx = fs.fruitTypeIndex
                if ftIdx ~= nil and ftIdx > 0 and ftIdx ~= (FruitType and FruitType.UNKNOWN or 0) then
                    fruit[ftIdx] = (fruit[ftIdx] or 0) + 1
                    samples[#samples + 1] = { ft = ftIdx, gs = fs.growthState or 0 }
                end
            end
        end
    end
    local entry = {}
    local gt = modeOf(ground)
    entry.groundType = enumName(FieldGroundType, gt, "FieldGroundType") or gt
    if nValid > 0 then
        local out = {}
        for k, v in pairs(soil) do out[k] = round(v / nValid, 2) end
        entry.soil = out
        local spt = modeOf(sprayType)
        entry.sprayType = spt
        entry.sprayTypeName = enumName(FieldSprayType, spt, "FieldSprayType") or enumName(SprayType, spt, "SprayType")
        local wl = arr()
        for st = 0, 15 do wl[#wl + 1] = weedCounts[st] or 0 end
        entry.weedStates = wl
        entry.samples = nValid
    end
    local ftIdx = modeOf(fruit)
    local ft = ftIdx ~= nil and g_fruitTypeManager:getFruitTypeByIndex(ftIdx) or nil
    if ft ~= nil then
        local growth, nCrop, nReady, nWithered, nCut = {}, 0, 0, 0, 0
        for _, sp in ipairs(samples) do
            if sp.ft == ftIdx then
                nCrop = nCrop + 1
                growth[sp.gs] = (growth[sp.gs] or 0) + 1
                if safe(ft.getIsHarvestReady, ft, sp.gs) then nReady = nReady + 1 end
                if safe(ft.getIsWithered, ft, sp.gs) then nWithered = nWithered + 1 end
                if safe(ft.getIsCut, ft, sp.gs) then nCut = nCut + 1 end
            end
        end
        entry.crop = ft.name
        entry.cropTitle = ft.fillType and ft.fillType.title or ft.name
        entry.plantsWeed = ft.plantsWeed ~= false
        entry.growthState = modeOf(growth) or 0
        entry.maxHarvestState = num(ft.maxHarvestingGrowthState)
        entry.harvestReady = nCrop > 0 and nReady * 2 >= nCrop
        entry.withered = nCrop > 0 and nWithered * 2 >= nCrop
        entry.cut = nCrop > 0 and nCut * 2 >= nCrop
    end
    return entry
end

FarmExport.otherCache = {}
FarmExport.otherQueue = {}
function FarmExport:collectOtherFields()
    if g_farmlandManager == nil or FieldState == nil or g_fruitTypeManager == nil then return nil end
    local farmId = myFarmId()
    local function fieldOf(fl)
        if fl.field ~= nil then return fl.field end
        return g_fieldManager and g_fieldManager.farmlandIdFieldMapping and g_fieldManager.farmlandIdFieldMapping[fl.id] or nil
    end
    if #FarmExport.otherQueue == 0 then
        local q = {}
        for _, fl in pairs(g_farmlandManager.farmlands or {}) do
            if fl.farmId ~= farmId and fieldOf(fl) ~= nil then q[#q + 1] = fl end
        end
        table.sort(q, function(a, b) return (a.id or 0) < (b.id or 0) end)
        FarmExport.otherQueue = q
    end
    local fs = FieldState.new()
    -- 6 fields per pass in play; the whole queue during prefill (pfForceAll: ~0.6 ms per field, hidden by the Start freeze) so the map is
    -- complete as soon as the player takes control instead of filling in over the next minute
    local budget = FarmExport.pfForceAll and #FarmExport.otherQueue or 6
    for _ = 1, budget do
        local fl = table.remove(FarmExport.otherQueue, 1)
        if fl == nil then break end
        local e = lightFieldState(fieldOf(fl), fs)
        if e ~= nil then
            e.farmlandId = fl.id
            e.id = fl.name or tostring(fl.id)
            FarmExport.otherCache[fl.id] = e
        end
    end
    local out = arr()
    for id, e in pairs(FarmExport.otherCache) do
        local fl = g_farmlandManager.farmlands and g_farmlandManager.farmlands[id]
        if fl == nil or fl.farmId ~= farmId then out[#out + 1] = e end -- a field bought since the last pass lives in `fields` now
    end
    table.sort(out, function(a, b) return a.farmlandId < b.farmlandId end)
    return out
end

function FarmExport:collectFarmlands()
    local result = arr()
    local farmId = myFarmId()
    if g_farmlandManager == nil then return result end
    local noOwner = FarmlandManager and FarmlandManager.NO_OWNER_FARM_ID or 0
    for _, fl in pairs(g_farmlandManager.farmlands or {}) do
        if fl.showOnFarmlandsScreen ~= false then
            local field = fl.field
            result[#result + 1] = {
                id = fl.id, name = fl.name, areaHa = round(fl.areaInHa or 0, 2),
                price = moneyOf(fl.price),
                owner = fl.farmId, owned = fl.farmId == farmId,
                forSale = fl.farmId == 0 or fl.farmId == noOwner,
                hasField = field ~= nil,
                fieldAreaHa = field and round(field.areaHa or 0, 2) or nil,
            }
        end
    end
    table.sort(result, function(a, b) return (a.id or 0) < (b.id or 0) end)
    return { pricePerHa = moneyOf(call(g_farmlandManager, "getPricePerHa")), farmlands = result }
end

function FarmExport:collectPlaceables()
    local result = arr()
    local farmId = myFarmId()
    local ps = g_currentMission.placeableSystem
    if ps == nil then return result end
    local totalUpkeep, totalValue = 0, 0
    for _, p in ipairs(ps.placeables) do
        if p.ownerFarmId == farmId then
            local up = num(call(p, "getDailyUpkeep")) or 0
            local val = num(call(p, "getSellPrice")) or 0
            totalUpkeep = totalUpkeep + up
            totalValue = totalValue + val
            local x, z
            if p.rootNode ~= nil then
                local px, _, pz = getWorldTranslation(p.rootNode)
                x, z = px, pz
            end
            result[#result + 1] = {
                id = uidOf(p), name = nameOf(p), typeName = p.typeName,
                price = moneyOf(call(p, "getPrice")),
                sellValue = round(val), dailyUpkeep = round(up, 2),
                incomePerHour = num(call(p, "getIncomePerHour")),
                x = x and round(x, 1) or nil, z = z and round(z, 1) or nil,
            }
        end
    end
    table.sort(result, function(a, b) return tostring(a.name) < tostring(b.name) end)
    return { totalDailyUpkeep = round(totalUpkeep, 2), totalSellValue = round(totalValue), placeables = result }
end

-- ---------------------------------------------------------------------------
-- One-shot: catalog (static game data) and probe (engine object layout)
-- ---------------------------------------------------------------------------

-- Colour of a crop on the in-game map (<mapColors default="r g b a"/> of the crop's xml, linear 0..1), read from the engine so that
-- crops added by a map or a mod are covered too. The table is an array {r,g,b,a} or has r/g/b keys: both are accepted.
local function mapColorOf(c)
    if type(c) ~= "table" then return nil end
    local r, g, b = c[1] or c.r, c[2] or c.g, c[3] or c.b
    if type(r) ~= "number" or type(g) ~= "number" or type(b) ~= "number" then return nil end
    local out = arr()
    out[1], out[2], out[3] = round(r, 4), round(g, 4), round(b, 4)
    return out
end

function FarmExport:collectCatalog()
    local d = { fillTypes = arr(), fruitTypes = arr(), animalTypes = arr() }
    for _, ft in ipairs(g_fillTypeManager.fillTypes or {}) do
        if ft ~= nil and ft.index ~= nil and ft.name ~= "UNKNOWN" then
            d.fillTypes[#d.fillTypes + 1] = {
                name = ft.name, title = ft.title, index = ft.index,
                pricePerLiter = round(num(ft.pricePerLiter), 4),
                massPerLiter = round(num(ft.massPerLiter), 5),
                unit = str(ft.unitShort),
            }
        end
    end
    local ftm = g_fruitTypeManager
    if ftm ~= nil then
        for _, f in ipairs(call(ftm, "getFruitTypes") or {}) do
            d.fruitTypes[#d.fruitTypes + 1] = {
                name = f.name, index = f.index, title = f.fillType and f.fillType.title or f.name,
                numGrowthStates = f.numGrowthStates,
                minHarvestState = num(f.minHarvestingGrowthState), maxHarvestState = num(f.maxHarvestingGrowthState),
                witheredState = num(f.witheredState), cutState = num(f.cutState),
                literPerSqm = num(f.literPerSqm), seedUsagePerSqm = num(f.seedUsagePerSqm),
                plantsWeed = f.plantsWeed,
                mapColor = mapColorOf(f.defaultMapColor),
            }
        end
    end
    local sys = g_currentMission.animalSystem
    if sys ~= nil and type(AnimalType) == "table" then
        for name, idx in pairs(AnimalType) do
            if type(name) == "string" and type(idx) == "number" then
                local t = call(sys, "getTypeByIndex", idx)
                d.animalTypes[#d.animalTypes + 1] = { name = name, index = idx, found = t ~= nil }
            end
        end
    end
    return d
end

-- keys and method names of an engine object, so unknown layouts can be checked after a first run
local function describe(obj)
    if type(obj) ~= "table" then return { kind = type(obj) } end
    local fields, tables, methods = {}, {}, {}
    local n = 0
    for k, v in pairs(obj) do
        if type(k) == "string" and n < 220 then
            local tv = type(v)
            if tv == "number" or tv == "boolean" then
                fields[k] = v
            elseif tv == "string" then
                fields[k] = #v <= 60 and v or (v:sub(1, 57) .. "...")
            elseif tv == "table" then
                tables[#tables + 1] = k
            elseif tv == "function" then
                methods[#methods + 1] = k
            end
            n = n + 1
        end
    end
    local seen, mt, depth = {}, getmetatable(obj), 0
    while type(mt) == "table" and depth < 5 do
        local idx = mt.__index
        if type(idx) == "table" and not seen[idx] then
            seen[idx] = true
            for k, v in pairs(idx) do
                if type(k) == "string" and type(v) == "function" and #methods < 300 then methods[#methods + 1] = k end
            end
            mt = getmetatable(idx)
        else
            break
        end
        depth = depth + 1
    end
    table.sort(tables); table.sort(methods)
    local ta, ma = arr(), arr()
    for _, k in ipairs(tables) do ta[#ta + 1] = k end
    for _, k in ipairs(methods) do ma[#ma + 1] = k end
    return { fields = fields, tables = ta, methods = ma }
end

-- ---------------------------------------------------------------------------
-- Section: rules (engine limits for field state levels, Precision Farming status)
-- ---------------------------------------------------------------------------

function FarmExport:collectRules()
    local mission = g_currentMission
    local d = { limits = {}, gameplay = {} }
    local fgs = mission and mission.fieldGroundSystem
    if fgs ~= nil and type(FieldDensityMap) == "table" then
        -- every density-map layer the engine knows (SPRAY_LEVEL, LIME_LEVEL, PLOW_LEVEL, STONE_LEVEL, ...): max value
        for k, v in pairs(FieldDensityMap) do
            if type(k) == "string" and type(v) == "number" then
                local mx = call(fgs, "getMaxValue", v)
                if num(mx) ~= nil then d.limits[k] = mx end
            end
        end
    end
    if Platform ~= nil and type(Platform.gameplay) == "table" then
        d.gameplay.useLimeCounter = Platform.gameplay.useLimeCounter
        d.gameplay.usePlowCounter = Platform.gameplay.usePlowCounter
    end
    -- unit display mod "Litres en Tonnes" (FS25_ChangeLiter2Tonnes): the app follows it when set to Auto.
    -- It shows solids as tonnes (liters * fillType.massPerLiter, liquids stay in liters) and prices per t or per 0.1 t.
    local units = { litersToTonnes = false, imperial = (g_i18n ~= nil and g_i18n.useMiles == true) or false }
    if type(g_modIsLoaded) == "table" and g_modIsLoaded["FS25_ChangeLiter2Tonnes"] then
        units.litersToTonnes = true
        local okE, env = pcall(function() return _G["FS25_ChangeLiter2Tonnes"] end)
        local set = okE and type(env) == "table" and env.LiterInTonnenSettings or nil
        if type(set) == "table" and type(set.pricePerTonne) == "boolean" then units.pricePerTonne = set.pricePerTonne end
    end
    d.units = units
    if type(FieldGroundType) == "table" then
        local gtl = arr()
        for k, v in pairs(FieldGroundType) do
            if type(k) == "string" and type(v) == "number" then gtl[#gtl + 1] = { name = k, value = v } end
        end
        table.sort(gtl, function(a, b) return a.value < b.value end)
        d.groundTypes = gtl
    end
    d.mp = FarmExport.role or FarmExport.detectRole()
    if ProductionPoint ~= nil and type(ProductionPoint.PROD_STATUS) == "table" then
        local ps = {}
        for k, v in pairs(ProductionPoint.PROD_STATUS) do if type(k) == "string" and type(v) == "number" then ps[k] = v end end
        d.productionStatus = ps -- real values of the engine enum (read in game, to confirm the names used by the productions section)
    end
    d.bank = { present = bankPresent(), version = bankPresent() and bankModVersion() or nil }
    d.ads = { present = type(g_modIsLoaded) == "table" and g_modIsLoaded["FS25_AdvancedDamageSystem"] == true or false, version = adsModVersion() }
    local pf, source = FarmExport.findPF()
    local info = { found = pf ~= nil, source = source, tries = FarmExport.pf and FarmExport.pf.tries or 0 }
    if pf ~= nil then
        info.maps = {}
        for _, key in ipairs({ "nitrogenMap", "pHMap", "soilMap" }) do
            local m = pf[key]
            if m ~= nil then
                local lo, hi = call(m, "getMinMaxValue")
                info.maps[key] = { maxValue = num(m.maxValue), min = num(lo), max = num(hi) }
            end
        end
        local api = {}
        for kind, cand in pairs(FarmExport.pfApi or {}) do api[kind] = cand[1] end
        info.api = api -- which per-position method answered (empty = none worked; see probe.json)
    end
    d.pf = info
    return d
end

-- ---------------------------------------------------------------------------
-- Section: mpdiag (multiplayer diagnostic, only written in a multiplayer session, ~20 passes then it stops)
-- Answers "what does THIS game really receive from the server?": raw role flags, who is in which farm, how many of my vehicles / buildings /
-- fields / contracts / loans are visible, and, per pass, how many sampled field points already carry data (the density maps of a joining
-- client arrive in batches: the share should grow from pass to pass). Read it from the client AND from the host and compare.
-- ---------------------------------------------------------------------------

local function fieldDataShare(fields, cap)
    local total, withGround, withFruit, points = 0, 0, 0, 0
    local fs = (FieldState ~= nil) and FieldState.new() or nil
    if fs == nil then return nil end
    for _, field in ipairs(fields) do
        if total >= cap then break end
        local cx, cz = call(field, "getCenterOfFieldWorldPosition")
        if cx ~= nil then
            total = total + 1
            local pts = samplePoints(field, cx, cz)
            for i = 1, math.min(#pts, 6) do
                local ok = pcall(function() fs:update(pts[i][1], pts[i][2]) end)
                if ok and fs.isValid ~= false then
                    points = points + 1
                    if (num(fs.groundType) or 0) ~= 0 then withGround = withGround + 1 end
                    if (num(fs.fruitTypeIndex) or 0) > 0 then withFruit = withFruit + 1 end
                end
            end
        end
    end
    return { fields = total, points = points, pointsWithGroundType = withGround, pointsWithCrop = withFruit }
end

function FarmExport:collectMpDiag()
    local role = FarmExport.role or FarmExport.detectRole()
    if not role.multiplayer then return nil end
    local mission = g_currentMission
    local farmId = myFarmId()
    FarmExport.mpdiagPass = (FarmExport.mpdiagPass or 0) + 1
    local mdi = type(mission.missionDynamicInfo) == "table" and mission.missionDynamicInfo or {}
    local d = {
        pass = FarmExport.mpdiagPass,
        role = role,
        sessionS = round((num(mission.time) or 0) / 1000),
        farmId = farmId,
        flags = {
            g_server = g_server ~= nil, g_client = g_client ~= nil, g_dedicatedServer = g_dedicatedServer ~= nil,
            connectedToDedicatedServer = mission.connectedToDedicatedServer, isMultiplayer = mdi.isMultiplayer,
            isMasterUser = mission.isMasterUser, missionDynamicInfoKeys = (function() local k = arr(); for key in pairs(mdi) do if type(key) == "string" then k[#k + 1] = key end end; table.sort(k); return k end)(),
        },
        hooks = { moneyHits = FarmExport.moneyHits or 0 },
    }
    local hl = arr()
    for _, h in ipairs(FarmExport.hookLog or {}) do hl[#hl + 1] = h end
    d.hooks.prefill = hl

    -- farms known to this game (the farm manager is replicated)
    local farms = arr()
    if g_farmManager ~= nil then
        for _, f in pairs(g_farmManager.farms or {}) do
            if type(f) == "table" then
                farms[#farms + 1] = { id = f.farmId, name = f.name, money = num(f.money), isMine = f.farmId == farmId }
            end
        end
        table.sort(farms, function(a, b) return (a.id or 0) < (b.id or 0) end)
    end
    d.farms = farms

    -- what of "my" world is visible here
    local vTotal, vMine, vMotor, vAds, vAdsCond = 0, 0, 0, 0, 0
    for _, v in pairs((mission.vehicleSystem and mission.vehicleSystem.vehicles) or {}) do
        vTotal = vTotal + 1
        if ownedBy(v, farmId) then
            vMine = vMine + 1
            if v.spec_motorized ~= nil then vMotor = vMotor + 1 end
            if type(v.spec_AdvancedDamageSystem) == "table" then
                vAds = vAds + 1
                if num(call(v, "getConditionLevel")) ~= nil then vAdsCond = vAdsCond + 1 end
            end
        end
    end
    local pTotal, pMine, pProd, pHusb, pAnimals = 0, 0, 0, 0, 0
    for _, p in pairs((mission.placeableSystem and mission.placeableSystem.placeables) or {}) do
        pTotal = pTotal + 1
        if ownedBy(p, farmId) then
            pMine = pMine + 1
            if p.spec_productionPoint ~= nil then pProd = pProd + 1 end
            if p.spec_husbandry ~= nil then
                pHusb = pHusb + 1
                pAnimals = pAnimals + (num(call(p, "getNumOfAnimals")) or 0)
            end
        end
    end
    local flTotal, flMine, flFields = 0, 0, 0
    local mineFields, otherFields = {}, {}
    for _, fl in pairs((g_farmlandManager and g_farmlandManager.farmlands) or {}) do
        flTotal = flTotal + 1
        local field = fl.field
        if field == nil and g_fieldManager ~= nil and g_fieldManager.farmlandIdFieldMapping ~= nil then
            field = g_fieldManager.farmlandIdFieldMapping[fl.id]
        end
        if fl.farmId == farmId then
            flMine = flMine + 1
            if field ~= nil then flFields = flFields + 1; mineFields[#mineFields + 1] = field end
        elseif field ~= nil then
            otherFields[#otherFields + 1] = field
        end
    end
    local mTotal, mMine = 0, 0
    for _, m in ipairs(call(g_missionManager, "getMissions") or {}) do
        mTotal = mTotal + 1
        if (m.farmId or m.ownerFarmId) == farmId then mMine = mMine + 1 end
    end
    d.visible = {
        vehicles = { total = vTotal, mine = vMine, motorized = vMotor, withAdsSpec = vAds, withAdsCondition = vAdsCond },
        placeables = { total = pTotal, mine = pMine, productionPoints = pProd, husbandries = pHusb, animals = pAnimals },
        farmlands = { total = flTotal, mine = flMine, fieldsMine = flFields },
        contracts = { total = mTotal, mine = mMine },
    }

    -- farm object: is the stats table replicated, is the money consistent with the farm list
    local farm = g_farmManager and g_farmManager:getFarmById(farmId)
    d.farm = {
        found = farm ~= nil, money = farm and num(farm.money) or nil, loan = farm and num(farm.loan) or nil,
        hasStats = farm ~= nil and type(farm.stats) == "table",
        statCount = (farm ~= nil and type(farm.stats) == "table" and type(farm.stats.statistics) == "table") and (function() local n = 0; for _ in pairs(farm.stats.statistics) do n = n + 1 end; return n end)() or 0,
    }

    -- market: do clients see selling stations and a price?
    local ss = mission.storageSystem
    local stations = call(ss, "getUnloadingStations")
    local nSt, price = 0, nil
    if type(stations) == "table" then
        for _, st in pairs(stations) do
            nSt = nSt + 1
            if price == nil and type(st.acceptedFillTypes) == "table" then
                for ftIdx in pairs(st.acceptedFillTypes) do
                    price = num(call(st, "getEffectiveFillTypePrice", ftIdx))
                    if price ~= nil then break end
                end
            end
        end
    end
    d.market = { stations = nSt, priceSample = price, priceMultiplier = EconomyManager and safe(EconomyManager.getPriceMultiplier) or nil }

    -- other mods: what an integration can reach from here
    local pf, pfSource = FarmExport.findPF()
    local nSampled = 0
    for _ in pairs(FarmExport.pfSampled or {}) do nSampled = nSampled + 1 end
    local bm = bankPresent() and mission.bankManager or nil
    local nLoans
    if bm ~= nil then
        local list = call(bm.repository, "getByFarm", farmId)
        nLoans = type(list) == "table" and #list or nil
    end
    d.mods = {
        pf = { found = pf ~= nil, source = pfSource, coverMap = pf ~= nil and pf.coverMap ~= nil, sampledFarmlands = nSampled },
        bank = { present = bankPresent(), manager = bm ~= nil, repository = bm ~= nil and bm.repository ~= nil, rateModel = bm ~= nil and bm.rateModel ~= nil, loansOfMyFarm = nLoans },
        ads = { present = type(g_modIsLoaded) == "table" and g_modIsLoaded["FS25_AdvancedDamageSystem"] == true or false },
    }

    -- field density: share of sampled points that already hold data (own fields, and a few of the others)
    d.density = { mine = fieldDataShare(mineFields, 40), others = fieldDataShare(otherFields, 20) }
    return d
end

function FarmExport:collectProbe()
    local mission = g_currentMission
    local farmId = myFarmId()
    local farm = g_farmManager and g_farmManager:getFarmById(farmId)
    local env = mission.environment
    local d = {}
    local function put(name, obj) if obj ~= nil then d[name] = describe(obj) end end

    put("farm", farm)
    put("farm.stats", farm and farm.stats)
    put("farm.stats.statistics", farm and farm.stats and farm.stats.statistics)
    put("farm.stats.finances", farm and farm.stats and farm.stats.finances)
    put("missionInfo", mission.missionInfo)
    put("environment", env)
    put("weather", env and env.weather)
    put("forecast", env and env.weather and env.weather.forecast)
    put("animalSystem", mission.animalSystem)

    for _, v in pairs((mission.vehicleSystem or {}).vehicles or {}) do
        if v.rootNode ~= nil and ownedBy(v, farmId) and not isPallet(v) and v.spec_motorized ~= nil then
            put("vehicle(motorized)", v)
            put("vehicle.spec_motorized", v.spec_motorized)
            put("vehicle.spec_motorized.motor", v.spec_motorized.motor)
            break
        end
    end
    local ps = mission.placeableSystem
    if ps ~= nil then
        local doneH, doneP = false, false
        for _, p in ipairs(ps.placeables) do
            if p.ownerFarmId == farmId then
                if not doneH and p.spec_husbandryAnimals ~= nil then
                    doneH = true
                    put("husbandry(placeable)", p)
                    local cs = p.spec_husbandryAnimals.clusterSystem
                    put("husbandry.clusterSystem", cs)
                    local list = call(cs, "getClusters")
                    if type(list) == "table" then
                        for _, c in pairs(list) do put("husbandry.cluster", c); break end
                    end
                end
                if not doneP and p.spec_productionPoint ~= nil and p.spec_productionPoint.productionPoint ~= nil then
                    doneP = true
                    local pp = p.spec_productionPoint.productionPoint
                    put("productionPoint", pp)
                    put("productionPoint.production", (pp.productions or {})[1])
                end
            end
        end
    end
    if g_farmlandManager ~= nil then
        for _, fl in pairs(g_farmlandManager.farmlands or {}) do
            if fl.field ~= nil and fl.farmId == farmId then
                put("farmland", fl)
                put("field", fl.field)
                put("field.fieldState", fl.field.fieldState)
                break
            end
        end
    end
    local ss = mission.storageSystem
    if ss ~= nil then
        for _, st in pairs(call(ss, "getUnloadingStations") or {}) do
            if st.isSellingPoint then put("sellingStation", st); break end
        end
    end
    if g_missionManager ~= nil then
        local list = call(g_missionManager, "getMissions") or {}
        put("mission", list[1])
    end
    do
        local pf = FarmExport.findPF()
        if pf ~= nil then
            put("pf", pf)
            put("pf.nitrogenMap", pf.nitrogenMap)
            put("pf.pHMap", pf.pHMap)
            put("pf.soilMap", pf.soilMap)
            -- maps of the in-game "Precision Farming" pages not exported yet (yield, seeding rate): API unknown, read it here first
            put("pf.yieldMap", pf.yieldMap)
            put("pf.seedRateMap", pf.seedRateMap)
            put("pf.coverMap", pf.coverMap)
            put("pf.farmlandStatistics", pf.farmlandStatistics)
            put("pf.harvestExtension", pf.harvestExtension)
        end
        put("fieldGroundSystem", mission.fieldGroundSystem)
    end
    if g_fruitTypeManager ~= nil then
        put("fruitType", call(g_fruitTypeManager, "getFruitTypeByIndex", 1))
    end
    if g_fillTypeManager ~= nil then
        local f = g_fillTypeManager:getFillTypeByIndex(2)
        put("fillType", f)
        put("fillType.economy", f and f.economy)
    end
    return d
end
