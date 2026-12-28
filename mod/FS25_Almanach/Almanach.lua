-- Almanach.lua  (v0.3)
-- Read-only exporter: writes the player's farm state as JSON files in
-- <profile>/modSettings/FS25_Almanach/ for an external desktop app.
-- Never changes the game. The only engine hook is Farm.changeBalance, wrapped
-- to *observe* money movements (the original is always called first, unchanged).
-- API usage cross-checked against the GIANTS LuaDoc / script dump.
-- Scope: native game; Precision Farming is read opportunistically when present.
-- Multiplayer (v0.7, DRAFT, never run in a real multiplayer session): the mod must be in the server's mod list like any other
-- mod. Each human player's game writes its own JSON files on its own PC from the state the server replicates to it (client-reader).
-- A dedicated server writes nothing. See Almanach.detectRole and the `mpdiag` section (what a client really receives).

local modName = g_currentModName or "FS25_Almanach"

Almanach = {}
Almanach.VERSION  = "1.3.8.0"
Almanach.SCHEMA   = 2
Almanach.dir      = nil
Almanach.seq      = 0
Almanach.failed   = {}   -- section -> error message (logged once per failure streak)
Almanach.methodErrors = {} -- engine method -> first error it threw (logged once per method): its value is left out, never written as 0
Almanach.storeCache = {}
Almanach.fin      = {}   -- farmId -> { [statName] = { income, expense, count } }
Almanach.maxSamples = 20 -- field sample points

-- milliseconds between exports, per section
Almanach.sections = {
    { name = "farm",        every = 2000,  fn = "collectFarm", anyFarm = true },
    { name = "finances",    every = 5000,  fn = "collectFinances" },
    -- loans of the "Bank And Credit" mod (FS25_BankCredit): nothing is written when that mod is not loaded
    { name = "bank",        every = 10000, fn = "collectBank" },
    { name = "vehicles",    every = 3000,  fn = "collectVehicles" },
    { name = "storage",     every = 10000, fn = "collectStorage" },
    { name = "productions", every = 10000, fn = "collectProductions" },
    { name = "husbandries", every = 10000, fn = "collectHusbandries" },
    -- a few fields per pass, the file is written at the end of a cycle (30 s); `timeAll`: the passes that write nothing are timed too
    { name = "fields",      every = 3000,  fn = "collectFields", timeAll = true },
    -- PF analysed share: ~115 ms per farmland in game -> only read while a menu is open (a hitch there is invisible), cached, writes no file
    { name = "pfsampled",   every = 2000,  fn = "collectPfSampled" },
    { name = "market",      every = 30000, fn = "collectMarket" },
    { name = "contracts",   every = 10000, fn = "collectContracts" },
    { name = "farmlands",   every = 60000, fn = "collectFarmlands" },
    -- outline of every field (static, written once the farmlands are ready, then skipped) and a slow round-robin crop/growth read of the
    -- fields the player does not own (6 fields per pass, ~2 ms) for the map screen
    { name = "fieldshapes", every = 30000, fn = "collectFieldShapes", doneFlag = "shapesDone" }, -- flag set once the file is written
    { name = "otherfields", every = 4000,  fn = "collectOtherFields" },
    -- farmlands WITHOUT a Field object (coffee / banana plantations of the Beans & Alpacas map...): the game still paints them from the fruit
    -- density map, so they are read on a coarse grid, a few ms per pass (writes a file only when something changed, at most every 8 s)
    { name = "plantations", every = 2500,  fn = "collectPlantations", timeAll = true },
    { name = "placeables",  every = 60000, fn = "collectPlaceables" },
    { name = "rules",       every = 60000, fn = "collectRules", anyFarm = true },
    -- multiplayer diagnostic: what THIS game (client or host) can actually read. Nothing is written in single player or on a dedicated server.
    -- Runs at +30 s, then every 30 s for 10 minutes (the field density maps reach a joining client in batches, so the early reads are partial).
    { name = "mpdiag",      every = 30000, fn = "collectMpDiag", anyFarm = true, maxRuns = 20 },
    -- one-shot sections: written once, `every` ms after the mission started
    { name = "catalog",     every = 8000,  fn = "collectCatalog", once = true, prefill = true }, -- also written at Start: the app needs it to name the plantation crops
    { name = "probe",       every = 20000, fn = "collectProbe",   once = true },
}
for i, s in ipairs(Almanach.sections) do
    s.timer = math.max(0, s.every - 400 * i) -- stagger the first tick over a few frames
end

addModEventListener(Almanach)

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
        elseif math.abs(v) < 1 then
            out[#out + 1] = string.format("%.8g", v) -- small values keep their digits: 0.00035 t/l is not 0.0003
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

function Almanach.toJSON(v)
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

-- obj:name(...) guarded: nil when obj or method is missing or the call errors (the error is then the third value)
local function callQuiet(obj, name, ...)
    if obj == nil or type(obj) ~= "table" then return nil end
    local f = obj[name]
    if type(f) ~= "function" then return nil end
    local ok, a, b = pcall(f, obj, ...)
    if ok then return a, b end
    return nil, nil, a
end

-- same, and an error is logged (once per method and mission) and listed in status.json: a swallowed error must not go unnoticed
local function call(obj, name, ...)
    local a, b, err = callQuiet(obj, name, ...)
    if err ~= nil and Almanach.methodErrors[name] == nil then
        Almanach.methodErrors[name] = tostring(err)
        print("[Almanach] ERROR in engine method '" .. tostring(name) .. "', its values are left out: " .. tostring(err))
    end
    return a, b
end

-- error shown in status.json under `key`: printed once per failure streak, cleared by err = nil
local function setError(key, err, label)
    if err ~= nil and Almanach.failed[key] == nil then
        print("[Almanach] ERROR in " .. label .. ": " .. tostring(err))
    end
    Almanach.failed[key] = err ~= nil and tostring(err) or nil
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
function Almanach.detectRole()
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

-- Returns true when the file was written. Nothing here may throw: an error would reach the game's own update loop.
function Almanach.writeFile(name, payload)
    local ok, err = pcall(function()
        local text = Almanach.toJSON(payload) -- before opening: a failed encoding must not leave an emptied file behind
        local f = io.open(Almanach.dir .. name .. ".json", "w")
        if f == nil then error("cannot open file", 0) end
        local okW, errW = pcall(function() f:write(text) end)
        f:close()
        if not okW then error(errW, 0) end
    end)
    setError("io:" .. name, not ok and (err or "unknown error") or nil, "file '" .. name .. ".json'")
    return ok
end

function Almanach.gameTime()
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

function Almanach.header(section)
    Almanach.seq = Almanach.seq + 1
    return {
        schema   = Almanach.SCHEMA,
        mod      = Almanach.VERSION,
        section  = section,
        seq      = Almanach.seq,
        session  = Almanach.session,
        wall     = getDate and getDate("%Y-%m-%dT%H:%M:%S") or nil,
        gameTime = Almanach.gameTime(),
        farmId   = myFarmId(),
        role     = Almanach.role and Almanach.role.name or nil, -- single | host | client (never dedicated: nothing is written there)
    }
end

-- ---------------------------------------------------------------------------
-- Money observer: wraps Farm.changeBalance, calls the original first, then logs
-- the movement per MoneyType (session totals). Any failure here is swallowed.
-- ---------------------------------------------------------------------------

function Almanach.installMoneyObserver()
    if Almanach.origChangeBalance ~= nil then return end
    if Farm == nil or type(Farm.changeBalance) ~= "function" then return end
    local orig = Farm.changeBalance
    Almanach.origChangeBalance = orig
    Farm.changeBalance = function(farm, amount, moneyType, ...)
        local r1, r2 = orig(farm, amount, moneyType, ...)
        pcall(function()
            if type(amount) ~= "number" or amount == 0 then return end
            local fid = farm.farmId
            if fid == nil or fid == 0 then return end
            Almanach.moneyHits = (Almanach.moneyHits or 0) + 1
            local key = "other"
            if type(moneyType) == "table" then
                key = moneyType.statistic or moneyType.name or moneyType.title or tostring(moneyType.id or "other")
            end
            local perFarm = Almanach.fin[fid]
            if perFarm == nil then perFarm = {}; Almanach.fin[fid] = perFarm end
            local e = perFarm[key]
            if e == nil then e = { income = 0, expense = 0, count = 0 }; perFarm[key] = e end
            if amount > 0 then e.income = e.income + amount else e.expense = e.expense - amount end
            e.count = e.count + 1
        end)
        return r1, r2
    end
end

function Almanach.removeMoneyObserver()
    if Almanach.origChangeBalance ~= nil and Farm ~= nil then
        Farm.changeBalance = Almanach.origChangeBalance
    end
    Almanach.origChangeBalance = nil
end

-- ---------------------------------------------------------------------------
-- Lifecycle
-- ---------------------------------------------------------------------------

-- A new mission (another savegame, or the same one reloaded) must start from a clean state, whether or not the engine sources this file
-- again: every cache below holds objects or numbers of the PREVIOUS mission (PF handle, farmland queue, session totals, one-shot flags).
function Almanach.resetSession()
    Almanach.failed = {}
    Almanach.methodErrors = {}
    Almanach.storeCache = {}
    enumCache = {}
    Almanach.pfApi = nil
    Almanach.fieldScan = nil
    Almanach.fin = {}
    Almanach.moneyHits = 0
    Almanach.timing = {}
    Almanach.statusTimer = 0
    Almanach.hookLog = {}
    Almanach.prefilled = nil
    Almanach.pfPrefilled = nil
    Almanach.pfForceAll = false
    Almanach.pf = nil
    Almanach.pfSampled = {}
    Almanach.pfSampledT = {}
    Almanach.pfIdleT = 0
    Almanach.pfLastForced = nil
    Almanach.shapesDone = nil
    Almanach.otherCache = {}
    Almanach.otherQueue = {}
    Almanach.plant = nil
    Almanach.mapInfoCache = nil
    Almanach.bankCache = nil
    Almanach.mpdiagPass = 0
    for i, s in ipairs(Almanach.sections) do
        s.every = s.baseEvery or s.every -- an interval raised by the watchdog goes back to its nominal value
        s.baseEvery = nil
        s.done = nil
        s.runs = nil
        s.timer = math.max(0, s.every - 400 * i)
    end
    -- identifies this mission in every file written below: the app drops files of another session (a stale file left by the previous
    -- savegame must never be shown, nor recorded in the history of this one)
    Almanach.sessionCount = (Almanach.sessionCount or 0) + 1
    local stamp = getDate and getDate("%Y%m%d%H%M%S") or "0"
    Almanach.session = string.format("%s-%d-%d", stamp, math.floor(g_time or 0), Almanach.sessionCount)
end

function Almanach:loadMap(name)
    Almanach.disabled = false
    Almanach.resetSession()
    Almanach.role = Almanach.detectRole()
    if Almanach.role.dedicated then
        -- no player, no dashboard: a dedicated server must not spend CPU or touch the disk for this
        Almanach.disabled = true
        print("[Almanach] v" .. Almanach.VERSION .. " dedicated server: export disabled, nothing is written here")
        return
    end
    Almanach.dir = getUserProfileAppPath() .. "modSettings/" .. modName .. "/"
    createFolder(Almanach.dir)
    Almanach.installMoneyObserver()
    print("[Almanach] v" .. Almanach.VERSION .. " loaded, role " .. Almanach.role.name .. ", output: " .. Almanach.dir)
end

function Almanach:deleteMap()
    Almanach.removeMoneyObserver()
    if Almanach.dir ~= nil then
        Almanach.writeFile("status", {
            schema = Almanach.SCHEMA, mod = Almanach.VERSION, running = false, session = Almanach.session,
            wall = getDate and getDate("%Y-%m-%dT%H:%M:%S") or nil,
        })
    end
    -- the mission is gone: a hook or update still wired to this instance (the file sourced again for the next mission) must do nothing
    Almanach.dir = nil
end

function Almanach.writeStatus()
    local errs = {}
    for k, v in pairs(Almanach.failed) do errs[k] = tostring(v) end
    Almanach.writeFile("status", {
        schema = Almanach.SCHEMA, mod = Almanach.VERSION, running = true, session = Almanach.session,
        wall = getDate and getDate("%Y-%m-%dT%H:%M:%S") or nil,
        seq = Almanach.seq,
        errors = errs,
        methodErrors = Almanach.methodErrors, -- engine methods that threw since the mission started (their values are missing from the export)
        timingMs = Almanach.timing, -- per section: last / max duration in ms of collect + encode + write, and run count
    })
end

Almanach.statusTimer = 0
Almanach.timing = {}

-- high resolution clock in seconds: engine getTimeSec (os.clock is not available in the game sandbox)
function Almanach.now()
    if type(getTimeSec) == "function" then
        local ok, t = pcall(getTimeSec)
        if ok and type(t) == "number" then return t end
    end
    if os ~= nil and type(os.clock) == "function" then return os.clock() end
    return nil
end

-- Returns false when the section has to be tried again (no farm yet, file not written), true otherwise.
function Almanach.runSection(s)
    -- spectator / no farm yet: only the sections that say something useful without a farm (connection heartbeat, rules, diagnostic)
    if not s.anyFarm and not hasFarm() then return false end
    local t0 = Almanach.now()
    local label = "section '" .. s.name .. "'"
    local ok, data = pcall(Almanach[s.fn], Almanach)
    if not ok then
        setError(s.name, data or "unknown error", label)
        return true
    end
    local written, err = true, nil
    if data ~= nil then
        local okH, payload = pcall(Almanach.header, s.name)
        if okH then
            payload.data = data
            written = Almanach.writeFile(s.name, payload)
        else
            written, err = false, payload or "unknown error"
        end
        if written and s.doneFlag ~= nil then Almanach[s.doneFlag] = true end
        if not written and s.name == "plantations" and Almanach.plant ~= nil then Almanach.plant.dirty = true end -- still to be written
    end
    setError(s.name, err, label)
    local t1 = Almanach.now()
    if (data ~= nil or s.timeAll) and t0 ~= nil and t1 ~= nil then
        local ms = (t1 - t0) * 1000
        local tm = Almanach.timing[s.name]
        if tm == nil then tm = { last = 0, max = 0, runs = 0 }; Almanach.timing[s.name] = tm end
        tm.last = round(ms, 2)
        tm.max = math.max(tm.max, tm.last)
        tm.runs = tm.runs + 1
        -- watchdog: a pass slower than 40 ms (about 2.5 frames) gets its interval doubled, up to x4
        if ms > 40 and s.name ~= "pfsampled" and not Almanach.pfForceAll then
            s.baseEvery = s.baseEvery or s.every
            if s.every < s.baseEvery * 4 then
                s.every = s.every * 2
                print(string.format("[Almanach] section '%s' took %.0f ms: interval raised to %d ms", s.name, ms, s.every))
            end
        end
    end
    return written
end

-- Heavy reads happen while the loading screen is still up, so the player never sees the freeze:
--  phase "loaded"  (Mission00.loadMission00Finished: world loaded, the game waits for the player to press Start):
--                  read the PF analysed share of every farmland (~115 ms each, ~3.5 s total). If PF or the farmlands are not ready
--                  yet, nothing is kept and phase "start" retries.
--  phase "start"   (Mission00.onStartMission: after the click on Start): first export of every regular section (cheap, ~60 ms)
--                  + PF reads that phase "loaded" could not do. The plantation grid is read to the end (capped, see
--                  PLANT_PREFILL_BUDGET) and the catalogue written; probe keeps its later schedule.
-- Errors are caught per section; the normal schedule continues afterwards.
function Almanach.prefill(phase)
    if Almanach.dir == nil then return end
    phase = phase or "start"
    local t0 = Almanach.now()
    -- hook log for mpdiag: do these hooks fire on a client, and when (ms since the mission object exists)?
    Almanach.hookLog = Almanach.hookLog or {}
    Almanach.hookLog[#Almanach.hookLog + 1] = { phase = phase, timeMs = g_currentMission and num(g_currentMission.time) or nil }
    -- A client joining a server: the field density maps are still streaming in, so a forced all-at-once read would freeze the join
    -- for ~3.5 s to read mostly empty fields. Clients keep the normal incremental schedule (menu-gated PF reads, 6 other fields / 4 s).
    local clientOnly = Almanach.role ~= nil and Almanach.role.name == "client"
    if phase == "loaded" then
        if clientOnly then return end
        if Almanach.pfPrefilled then return end
        Almanach.pfForceAll = true
        local order = {}
        for _, s in ipairs(Almanach.sections) do if s.name == "pfsampled" then order[1] = s end end
        local ok, err = pcall(Almanach.runSection, order[1])
        Almanach.pfForceAll = false
        if not ok then print("[Almanach] prefill(loaded) error: " .. tostring(err)) end
        Almanach.pfPrefilled = next(Almanach.pfSampled) ~= nil
        local t1 = Almanach.now()
        local n = 0
        for _ in pairs(Almanach.pfSampled) do n = n + 1 end
        print(string.format("[Almanach] prefill(loaded): %d farmlands read in %.0f ms%s", n,
            (t0 ~= nil and t1 ~= nil) and (t1 - t0) * 1000 or -1, Almanach.pfPrefilled and "" or " (PF or farmlands not ready, retry at start)"))
        Almanach.timing = {}
        return
    end
    if Almanach.prefilled then return end
    Almanach.prefilled = true
    Almanach.pfForceAll = not clientOnly
    local order = {}
    for _, s in ipairs(Almanach.sections) do if s.name == "pfsampled" then order[#order + 1] = s end end
    for _, s in ipairs(Almanach.sections) do if s.name ~= "pfsampled" and (not s.once or s.prefill) then order[#order + 1] = s end end
    for _, s in ipairs(order) do
        local ok, err = pcall(Almanach.runSection, s)
        if not ok then print("[Almanach] prefill error in '" .. s.name .. "': " .. tostring(err)) end
        s.timer = 0
    end
    Almanach.pfForceAll = false
    local t1 = Almanach.now()
    -- what the Start freeze costs for the plantations and the catalogue, to be read in log.txt
    local P = Almanach.plant
    if P ~= nil and not P.none then
        local tp, tc = Almanach.timing.plantations, Almanach.timing.catalog
        print(string.format("[Almanach] prefill(start): plantations %s, %d cells followed, %.0f ms; catalog %.0f ms",
            P.phase == "refresh" and "complete" or "INCOMPLETE (goes on in play)", #P.list, tp and tp.last or -1, tc and tc.last or -1))
    end
    local parts = {}
    for name, tm in pairs(Almanach.timing) do parts[#parts + 1] = string.format("%s %.0f", name, tm.last) end
    table.sort(parts)
    Almanach.timing = {}
    Almanach.writeStatus()
    if t0 ~= nil and t1 ~= nil then
        print(string.format("[Almanach] prefill(start) done in %.0f ms (%s)", (t1 - t0) * 1000, table.concat(parts, ", ")))
    end
end

local function hookMission(fnName, phase)
    if Mission00 ~= nil and Mission00[fnName] ~= nil and Utils ~= nil and Utils.appendedFunction ~= nil then
        Mission00[fnName] = Utils.appendedFunction(Mission00[fnName], function()
            local ok, err = pcall(Almanach.prefill, phase)
            if not ok then print("[Almanach] prefill(" .. phase .. ") failed: " .. tostring(err)) end
        end)
    end
end
hookMission("loadMission00Finished", "loaded")
hookMission("onStartMission", "start")

function Almanach:update(dt)
    local mission = g_currentMission
    if Almanach.disabled or mission == nil or not mission.isMissionStarted or Almanach.dir == nil then return end

    -- one section per frame, the most overdue first: the prefill leaves every timer in step, so several would otherwise add up in one frame
    local due, late = nil, nil
    for _, s in ipairs(Almanach.sections) do
        if not s.done then
            s.timer = s.timer + dt
            local over = s.timer - s.every
            if over >= 0 and (late == nil or over > late) then due, late = s, over end
        end
    end
    if due ~= nil then
        due.timer = 0
        if due.maxRuns ~= nil then
            due.runs = (due.runs or 0) + 1
            if due.runs >= due.maxRuns then due.done = true end
        end
        local settled = Almanach.runSection(due)
        if due.once and settled then due.done = true end -- not written: tried again after `every` ms
    end

    Almanach.statusTimer = Almanach.statusTimer + dt
    if Almanach.statusTimer >= 5000 then
        Almanach.statusTimer = 0
        Almanach.writeStatus()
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

-- Where the map's overview (PDA) image lives, so the app can read it itself from the player's own files: base-game maps
-- (loose data/maps/<map>/textures/ui/overview.dds) and map mods (an entry of the mod's zip). Official DLC maps sit in an
-- encrypted archive that only the game can open, so for those the app gets the size of the terrain but no picture.
-- The map's XML declares the image (<map width=".." imageFilename="..">); the game draws that image over TWICE the terrain
-- (the map is the central half, checked on 5 maps against their height maps). Everything is guarded; missing fields stay nil.
local function joinPath(base, rel)
    if rel == nil then return nil end
    local gameDir = safe(getAppBasePath)
    if type(gameDir) == "string" and rel:sub(1, 6) == "$data/" then
        return (gameDir:gsub("\\", "/")) .. "data/" .. rel:sub(7)
    end
    if rel:match("^%a:[/\\]") or rel:sub(1, 1) == "/" then return rel end
    if base == nil then return nil end
    base = base:gsub("\\", "/")
    if base:sub(-1) ~= "/" then base = base .. "/" end
    return base .. rel
end

function Almanach.collectMapInfo()
    if Almanach.mapInfoCache ~= nil then return Almanach.mapInfoCache end
    local mission = g_currentMission
    local mi = mission and mission.missionInfo
    local info = { terrainSize = num(mission and mission.terrainSize) }
    local ok = pcall(function()
        local gameDir = safe(getAppBasePath)
        info.gameDir = type(gameDir) == "string" and (gameDir:gsub("\\", "/")) or nil
        info.baseDirectory = mi and str(mi.baseDirectory) or nil
        info.mapXMLFilename = mi and str(mi.mapXMLFilename) or nil
        local md = g_mapManager and mi and call(g_mapManager, "getMapDataByMapId", mi.mapId)
        local customEnv
        if type(md) == "table" then
            info.dataBaseDirectory = str(md.baseDirectory)
            info.dataMapXMLFilename = str(md.mapXMLFilename)
            customEnv = str(md.customEnvironment)
        end
        local modInfo = customEnv and g_modManager and call(g_modManager, "getModByName", customEnv)
        info.modFile = modInfo and str(modInfo.modFile) or nil
        local xmlPath = joinPath(info.dataBaseDirectory or info.baseDirectory, info.dataMapXMLFilename or info.mapXMLFilename)
        if xmlPath == nil then return end
        info.mapXMLPath = xmlPath
        local h = safe(loadXMLFile, "almanachMapInfo", xmlPath)
        if type(h) == "number" and h > 0 then
            info.imageFilename = str(safe(getXMLString, h, "map#imageFilename"))
            info.width = num(safe(getXMLInt, h, "map#width"))
            safe(delete, h)
            info.imagePath = joinPath(info.dataBaseDirectory or info.baseDirectory, info.imageFilename)
        end
    end)
    if not ok then info.error = true end
    -- only cache once the mission knows its terrain (the first call can come before the map is fully loaded)
    if info.terrainSize ~= nil then Almanach.mapInfoCache = info end
    return info
end

function Almanach:collectFarm()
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
        map = Almanach.collectMapInfo(),
        sessionTimeMs = num(mission.time),
    }
    -- multiplayer info for the app: a client that just joined still receives the world (field maps stream in over several minutes)
    local role = Almanach.role or Almanach.detectRole()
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

function Almanach:collectFinances()
    local farmId = myFarmId()
    local farm   = g_farmManager and g_farmManager:getFarmById(farmId)
    local d = { money = farm and farm.money or nil, loan = farm and farm.loan or nil }

    -- observed since this game session started (not since the savegame was created)
    local byType, inc, exp = {}, 0, 0
    for key, e in pairs(Almanach.fin[farmId] or {}) do
        byType[key] = { income = round(e.income), expense = round(e.expense), count = e.count }
        inc = inc + e.income
        exp = exp + e.expense
    end
    d.session = { income = round(inc), expense = round(exp), net = round(inc - exp), byType = byType }
    -- Farm.changeBalance runs where the money is booked (the server). A pure client may see none or only some of the movements, so one
    -- hit proves nothing: `observed` tells the app whether the session totals above can be trusted.
    d.session.observed = Almanach.role ~= nil and Almanach.role.isServer == true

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

function Almanach:collectBank()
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
        local list = {} -- a copy: the returned table may be the mod's own list, which must keep its order
        for _, l in ipairs(call(repo, "getByFarm", farmId) or {}) do list[#list + 1] = l end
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
    local c = Almanach.bankCache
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
        Almanach.bankCache = c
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
    local c = Almanach.storeCache[xml]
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
    Almanach.storeCache[xml] = c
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

-- 0..1 -> %, nil when unknown (never 0 for a value that could not be read)
local function percentOf(v)
    if num(v) == nil then return nil end
    return round(v * 100, 1)
end

function Almanach:collectVehicles()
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
                damage    = percentOf(call(v, "getDamageAmount")),
                wear      = percentOf(call(v, "getWearTotalAmount")),
                dirt      = percentOf(call(v, "getDirtAmount")),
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
        -- a multiplayer client receives ONE sample object per group of identical objects, plus their number (PlaceableObjectStorage:onReadStream);
        -- on the server numObjects = #objects
        local n = num(info.numObjects) or count
        if count == 1 and n > 1 and #info.objects == 1 then level = level * n; count = n end
        if count > 0 and ftIdx ~= nil then
            contents[#contents + 1] = { fillType = fillTypeName(ftIdx), title = fillTypeTitle(ftIdx), level = round(level), count = count }
        end
        total = total + math.max(count, n)
    end
    return contents, total
end

function Almanach:collectStorage()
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
        -- keyed by object, not a list: ipairs finds no bale at all
        for _, item in pairs(itemSystem.itemsToSave or {}) do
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

function Almanach:collectProductions()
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
                local level, cap = num(call(pp, "getFillLevel", ftId)), num(call(pp, "getCapacity", ftId))
                if level ~= nil and (level > 0 or (cap or 0) > 0 or needIn[ftId]) then -- unreadable level: no row rather than an empty tank
                    inputs[#inputs + 1] = {
                        fillType = fillTypeName(ftId), title = fillTypeTitle(ftId),
                        level = round(level), capacity = round(cap), needed = needIn[ftId] == true,
                    }
                end
            end
            local outputs = arr()
            for _, ftId in ipairs(pp.outputFillTypeIdsArray or {}) do
                local level, cap = num(call(pp, "getFillLevel", ftId)), num(call(pp, "getCapacity", ftId))
                local mode = "keep"
                local m = call(pp, "getOutputDistributionMode", ftId)
                if ProductionPoint ~= nil and ProductionPoint.OUTPUT_MODE ~= nil then
                    if m == ProductionPoint.OUTPUT_MODE.DIRECT_SELL then mode = "sell"
                    elseif m == ProductionPoint.OUTPUT_MODE.AUTO_DELIVER then mode = "deliver" end
                end
                if level ~= nil and (level > 0 or (cap or 0) > 0 or needOut[ftId]) then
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
    local level = num(call(p, "getHusbandryFillLevel", ft.index))
    if level == nil then return nil end -- unreadable is not empty
    return { level = round(level), capacity = round(cap) }
end

-- Engine flow of a husbandry input: litres per game hour as the husbandry itself drains its stock (food: getFoodLitersPerHour,
-- water: spec_husbandryWater.litersPerHour). The engine multiplies it by environment.timeAdjustment each hour, so the
-- real drain per game day is perHour * 24 * timeAdjustment (fallback 1 / daysPerPeriod). Returns perHour, perDay (nil when unknown).
local function husbandryFlow(p, getter, specName, field)
    local perHour = getter and num(call(p, getter)) or nil
    if perHour == nil then
        local spec = p[specName]
        if type(spec) == "table" then perHour = num(spec[field or "litersPerHour"]) end
    end
    if perHour == nil then return nil, nil end
    local env = g_currentMission and g_currentMission.environment
    local adj = env and num(env.timeAdjustment)
    if adj == nil or adj <= 0 then
        local dpp = env and num(env.daysPerPeriod)
        adj = (dpp ~= nil and dpp > 0) and (1 / dpp) or 1
    end
    return round(perHour, 2), round(perHour * 24 * adj, 0)
end

-- Feeding rules of an animal type (animalFoodSystem:getAnimalFood): how the engine splits the hourly flow between the food groups.
-- PARALLEL = every group is eaten at the same time, each for `eatWeight` of the flow (weights normalised to 1); the percentage in the
-- group's label (info row title) is its productionWeight, not its eatWeight. Order = pairs() order, the same as getFoodInfos.
local function foodRules(typeIdx)
    local sys = g_currentMission and g_currentMission.animalFoodSystem
    if sys == nil or typeIdx == nil then return nil end
    local af = call(sys, "getAnimalFood", typeIdx)
    if type(af) ~= "table" or type(af.groups) ~= "table" then return nil end
    local groups = arr()
    for _, g in pairs(af.groups) do
        if type(g) == "table" then
            groups[#groups + 1] = { eatWeight = round(num(g.eatWeight), 4), productionWeight = round(num(g.productionWeight), 4) }
        end
    end
    local ct = af.consumptionType
    if type(ct) == "number" then
        ct = (AnimalFoodSystem and enumName(AnimalFoodSystem.CONSUMPTION_TYPE, ct, "AnimalFoodConsumption")) or tostring(ct)
    end
    return { consumptionType = str(ct), groups = groups }
end

-- The health row repeats `health`, and its title is in the game's language: dropped here, where that label is known.
local function withoutHealthRow(rows)
    local ok, label = pcall(function() return g_i18n:getText("ui_horseHealth") end)
    if not ok then return rows end
    local out = arr()
    for _, row in ipairs(rows) do
        if row.title ~= label then out[#out + 1] = row end
    end
    return out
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
        infos     = withoutHealthRow(infoRows(infos)),
        fields    = fields, -- raw engine fields of the cluster (reproduction, pregnancy, ...); layout checked via probe.json
    }
end

function Almanach:collectHusbandries()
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
                    local w = num(e.animals) or 0 -- mean over the animals, not over the groups
                    if e.health and w > 0 then hSum = hSum + e.health * w; hN = hN + w end
                    if #clusters < 40 then clusters[#clusters + 1] = e end
                end
            end

            -- outputs / storage levels the husbandry exposes (milk, manure, eggs, wool, ...)
            local outputs = arr()
            if p.getHusbandryCapacity ~= nil and g_fillTypeManager ~= nil then
                for _, ft in ipairs(g_fillTypeManager.fillTypes or {}) do
                    if ft ~= nil and ft.index ~= nil and ft.name ~= "STRAW" and ft.name ~= "WATER" then
                        local cap = call(p, "getHusbandryCapacity", ft.index)
                        local level = cap ~= nil and cap > 0 and num(call(p, "getHusbandryFillLevel", ft.index)) or nil
                        if level ~= nil then
                            outputs[#outputs + 1] = {
                                fillType = ft.name, title = ft.title or ft.name,
                                level = round(level), capacity = round(cap),
                            }
                        end
                    end
                end
            end

            local gpf, pf = call(p, "getGlobalProductionFactor"), call(p, "getProductionFactor")
            local foodTotal = num(call(p, "getTotalFood"))
            local foodPerHour, foodPerDay = husbandryFlow(p, "getFoodLitersPerHour", "spec_husbandryFood")
            local waterPerHour, waterPerDay = husbandryFlow(p, nil, "spec_husbandryWater")
            -- straw eaten, manure made from it and slurry: the manure and slurry flows are the MAXIMUM (the engine multiplies them by the feeding factor)
            local strawPerHour, strawPerDay = husbandryFlow(p, nil, "spec_husbandryStraw", "inputLitersPerHour")
            local manurePerHour, manurePerDay = husbandryFlow(p, nil, "spec_husbandryStraw", "outputLitersPerHour")
            local slurryPerHour, slurryPerDay = husbandryFlow(p, nil, "spec_husbandryLiquidManure")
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
                foodTotal = foodTotal,
                foodCapacity = foodTotal ~= nil and num(call(p, "getFoodCapacity")) or nil, -- alone it would read as an empty trough
                food = infoRows(call(p, "getFoodInfos")),
                -- consumption flow (litres per game day, engine value) + raw engine litres per hour (to cross-check)
                foodPerDay = foodPerDay, foodPerHour = foodPerHour,
                foodRules = foodRules(typeIdx),
                waterPerDay = waterPerDay, waterPerHour = waterPerHour,
                strawPerDay = strawPerDay, strawPerHour = strawPerHour,
                manurePerDay = manurePerDay, manurePerHour = manurePerHour,
                slurryPerDay = slurryPerDay, slurryPerHour = slurryPerHour,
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
                if #pts < Almanach.maxSamples and insidePolygon(x, z, xs, zs) then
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

-- mean level per soil key over the points that carry it; a level the engine does not give is left out, not averaged as 0
local function addSoil(sum, n, fs)
    for k, f in pairs(SOIL_KEYS) do
        local v = num(fs[f])
        if v ~= nil then sum[k] = (sum[k] or 0) + v; n[k] = (n[k] or 0) + 1 end
    end
end

local function soilMeans(sum, n)
    local out = {}
    for k, v in pairs(sum) do out[k] = round(v / n[k], 2) end
    return out
end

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

function Almanach.findPF()
    local c = Almanach.pf
    if c ~= nil and c.obj ~= nil then return c.obj, c.source end
    c = c or { tries = 0 }
    Almanach.pf = c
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
    Almanach.pfApi = Almanach.pfApi or {}
    local known = Almanach.pfApi[kind]
    local list = known and { known } or PF_READ[kind]
    for _, cand in ipairs(list) do
        local v = (known and call or callQuiet)(map, cand[1], x, z) -- a wrong guess may throw while the right name is searched
        if num(v) ~= nil then
            if cand[2] and PF_CONVERT[kind] then
                local cv = call(map, PF_CONVERT[kind], v)
                if num(cv) ~= nil then v = cv end
            end
            Almanach.pfApi[kind] = cand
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

-- Precision Farming per-farmland counters (the game's own "statistics" page of PF): farmlandStatistics holds one statistic
-- object per farmland with two counter tables, periodCounter (current period) and totalCounter (since the start).
-- Names seen in game: usedFuel, usedLime, usedMineralFertilizer, usedManure, usedSeeds, usedHerbicide, yield, yieldWeight,
-- yieldBestPrice, subsidies, soilSampleCosts. Every numeric counter is exported as is (units are the engine's, the app labels them);
-- the farmland is looked up in statisticsByFarmland first, then in statistics.
local function pfCounter(c)
    if type(c) ~= "table" then return nil end
    local out, n = {}, 0
    for k, v in pairs(c) do
        local x = num(v)
        if type(k) == "string" and x ~= nil and n < 40 then out[k] = round(x, 2); n = n + 1 end
    end
    if next(out) == nil then return nil end
    return out
end

local function pfFarmlandStats(pf, farmlandId)
    local fst = pf and pf.farmlandStatistics
    if type(fst) ~= "table" then return nil end
    local st
    for _, key in ipairs({ "statisticsByFarmland", "statistics" }) do
        local t = fst[key]
        if type(t) == "table" and type(t[farmlandId]) == "table" then st = t[farmlandId]; break end
    end
    if st == nil then return nil end
    local period, total = pfCounter(st.periodCounter), pfCounter(st.totalCounter)
    if period == nil and total == nil then return nil end
    return { period = period, total = total }
end

Almanach.pfSampled  = {}   -- farmlandId -> share (0..1) of the farmland analysed (PF)
Almanach.pfSampledT = {}   -- farmlandId -> time (s) of the last refresh

-- getFarmlandSampleState costs ~115 ms per farmland in game (3.5 s for 30 in one pass = visible freeze). So:
--  * reads happen while a GUI/menu is open (up to 2 farmlands per call, the player is not looking at the 3D view);
--  * with no menu open, nothing is read, except one farmland every 30 s once 10 min of play passed without any cached value;
--  * stalest first, never-read first: 120 s when not fully analysed, 900 s when it is (>= 0.99).
-- Returns nil on purpose: nothing is written, collectFields reads the cache (`sampled` is absent until read).
local function menuIsOpen()
    local ok, v = pcall(function() return g_gui ~= nil and g_gui:getIsGuiVisible() end)
    return ok and v == true
end

function Almanach:collectPfSampled()
    local pf = Almanach.findPF()
    if pf == nil or pf.coverMap == nil or g_farmlandManager == nil then return nil end
    local now = Almanach.now() or 0
    local force = Almanach.pfForceAll == true
    local menu = menuIsOpen() or force
    if not menu then
        Almanach.pfIdleT = (Almanach.pfIdleT or 0) + 2
        if next(Almanach.pfSampled) ~= nil or Almanach.pfIdleT < 600 or (now - (Almanach.pfLastForced or -1e9)) < 30 then return nil end
        Almanach.pfLastForced = now
    end
    local farmId = myFarmId()
    local due = {}
    for _, fl in pairs(g_farmlandManager.farmlands or {}) do
        if fl.farmId == farmId and (fl.field ~= nil or (g_fieldManager ~= nil and g_fieldManager.farmlandIdFieldMapping ~= nil and g_fieldManager.farmlandIdFieldMapping[fl.id] ~= nil)) then
            local t = Almanach.pfSampledT[fl.id]
            local age = (t == nil) and math.huge or (now - t)
            local ttl = force and math.huge or (((Almanach.pfSampled[fl.id] or 0) >= 0.99) and 900 or 120)
            if age >= ttl then due[#due + 1] = { fl = fl, age = age } end
        end
    end
    table.sort(due, function(a, b) return a.age > b.age end)
    for k = 1, (force and #due) or math.min(menu and 2 or 1, #due) do
        local fl = due[k].fl
        local t0 = Almanach.now()
        Almanach.pfSampled[fl.id] = num(call(pf.coverMap, "getFarmlandSampleState", fl.id))
        Almanach.pfSampledT[fl.id] = now
        local t1 = Almanach.now()
        if t0 ~= nil and t1 ~= nil then
            local ms = round((t1 - t0) * 1000, 2)
            local tm = Almanach.timing.pfsampled
            if tm == nil then tm = { last = 0, max = 0, runs = 0 }; Almanach.timing.pfsampled = tm end
            tm.last = ms; tm.max = math.max(tm.max, ms); tm.runs = tm.runs + 1
        end
    end
    return nil
end

local function fieldOf(fl)
    if fl.field ~= nil then return fl.field end
    return g_fieldManager ~= nil and g_fieldManager.farmlandIdFieldMapping ~= nil and g_fieldManager.farmlandIdFieldMapping[fl.id] or nil
end

-- { points on soil 1, 2, 3, 4 }, nil when no point is on a known soil
local function soilCounts(bySoil)
    local out, total = arr(), 0
    for t = 1, 4 do out[t] = bySoil[t] or 0; total = total + out[t] end
    if total == 0 then return nil end
    return out
end

-- reads the owned fields of `list` (farmlands) into cache[farmlandId]
local function readFields(list, farmId, pf, fs, cache)
    for _, fl in ipairs(list) do
        local field = fieldOf(fl)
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
                local soil, soilPts, soilN = {}, {}, 0
                local sprayType, ground = {}, {}
                local weedCounts = {}   -- weed map state -> number of sample points (states are labels, not levels: never average them)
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
                        addSoil(soil, soilPts, fs)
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
                    entry.soil = soilMeans(soil, soilPts)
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
                            -- sample points per soil type 1..4: the optimal pH depends on the soil, so a mixed field needs the mix
                            soilCounts = soilCounts(pfSoil),
                            -- relative yield of the last harvest (mean over the sample points that have one, % of the expected yield, 50..125)
                            -- and the share (0..1) of the points that have one; seeding rate used (1 low, 2 standard, 3 high)
                            yield = pfYn > 0 and round(pfY / pfYn, 1) or nil,
                            yieldShare = soilN > 0 and round(pfYn / soilN, 2) or nil,
                            seedRate = modeOf(pfSeed),
                            -- share (0..1) of the farmland analysed by soil samples; PF hides N/pH/soil type until analysed.
                            -- Source: pfModule.coverMap:getFarmlandSampleState (used by PF's own environmental score).
                            sampled = Almanach.pfSampled[fl.id],
                        }
                    end
                end
            end
            if pf ~= nil then
                local okS, stats = pcall(pfFarmlandStats, pf, fl.id)
                if okS and stats ~= nil then entry.pfStats = stats end
            end
            cache[fl.id] = entry
        end
    end
end

-- Owned fields are read a few per pass (all at once took ~26 ms for 30 fields, more on a bigger farm) and the file is written when the
-- cycle is complete, so it never shows half a farm. A cycle starts every 10 passes (30 s), or at once for a field bought since the last one.
-- The Start prefill still reads everything in one go (hidden by the freeze).
Almanach.FIELDS_PER_PASS = 4
Almanach.FIELDS_CYCLE = 10
function Almanach:collectFields()
    if g_farmlandManager == nil then return arr() end
    local farmId = myFarmId()
    local force = Almanach.pfForceAll == true
    local F = Almanach.fieldScan
    if F == nil or F.farmId ~= farmId then
        F = { farmId = farmId, cache = {}, queue = {}, passes = Almanach.FIELDS_CYCLE, active = false }
        Almanach.fieldScan = F
    end
    F.passes = F.passes + 1
    if not F.active then
        local full = force or F.passes >= Almanach.FIELDS_CYCLE
        local q = {}
        for _, fl in pairs(g_farmlandManager.farmlands or {}) do
            if fl.farmId == farmId and fieldOf(fl) ~= nil and (full or F.cache[fl.id] == nil) then q[#q + 1] = fl end
        end
        if #q == 0 and not full then return nil end
        table.sort(q, function(a, b) return (a.id or 0) < (b.id or 0) end)
        F.queue, F.active, F.err = q, true, nil
        if full then F.passes = 0 end
    end

    local pf = Almanach.findPF()
    local fs = (FieldState ~= nil) and FieldState.new() or nil
    local t0, n = Almanach.now(), 0
    while #F.queue > 0 do
        if not force and n > 0 then
            local t = Almanach.now()
            if n >= Almanach.FIELDS_PER_PASS or (t0 ~= nil and t ~= nil and t - t0 > 0.004) then return nil end -- the rest on the next pass
        end
        n = n + 1
        local fl = table.remove(F.queue, 1)
        local ok, err = pcall(readFields, { fl }, farmId, pf, fs, F.cache)
        if not ok then
            F.err = F.err or err or "unknown error"
            F.cache[fl.id] = F.cache[fl.id] or false -- false = tried, waits for the next full cycle
        end
    end
    F.active = false

    local result = arr()
    for id, e in pairs(F.cache) do
        local fl = g_farmlandManager.farmlands and g_farmlandManager.farmlands[id]
        if e and fl ~= nil and fl.farmId == farmId then result[#result + 1] = e end -- not a field sold since
    end
    setError("fields:read", F.err, "section 'fields'")
    if F.err ~= nil and #result == 0 then return nil end -- nothing readable: no file rather than "no field"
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

function Almanach:collectMarket()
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

-- Completion: the field m.completion, never m:getCompletion(). The server refreshes it while the contract runs and sends it to the clients
-- (AbstractMission:updateTick, writeUpdateStream / readUpdateStream); it is 0 before the start. The getter is not a pure read:
-- getFieldCompletion() on a contract that was never started throws and leaves it half initialised (AbstractFieldMission.lua:472), so the
-- game's own update then throws every frame; on a running one it moves the index of the partition the engine measures next; and a client
-- that joined late has nothing to compute it from.

function Almanach:collectContracts()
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
            completion  = percentOf(m.completion),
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
function Almanach:collectFieldShapes()
    if Almanach.shapesDone or g_farmlandManager == nil then return nil end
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
    local soil, soilPts, sprayType, weedCounts = {}, {}, {}, {}
    for k, pt in ipairs(pts) do
        if k == 1 or (k % 2 == 0 and nValid < 9) then
            local ok = pcall(function() fs:update(pt[1], pt[2]) end)
            if ok and fs.isValid ~= false then
                nValid = nValid + 1
                addSoil(soil, soilPts, fs)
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
        entry.soil = soilMeans(soil, soilPts)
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

Almanach.otherCache = {}
Almanach.otherQueue = {}
function Almanach:collectOtherFields()
    if g_farmlandManager == nil or FieldState == nil or g_fruitTypeManager == nil then return nil end
    local farmId = myFarmId()
    local function fieldOf(fl)
        if fl.field ~= nil then return fl.field end
        return g_fieldManager and g_fieldManager.farmlandIdFieldMapping and g_fieldManager.farmlandIdFieldMapping[fl.id] or nil
    end
    if #Almanach.otherQueue == 0 then
        local q = {}
        for _, fl in pairs(g_farmlandManager.farmlands or {}) do
            if fl.farmId ~= farmId and fieldOf(fl) ~= nil then q[#q + 1] = fl end
        end
        table.sort(q, function(a, b) return (a.id or 0) < (b.id or 0) end)
        Almanach.otherQueue = q
    end
    local fs = FieldState.new()
    -- 6 fields per pass in play; the whole queue during prefill (pfForceAll: ~0.6 ms per field, hidden by the Start freeze) so the map is
    -- complete as soon as the player takes control instead of filling in over the next minute
    local budget = Almanach.pfForceAll and #Almanach.otherQueue or 6
    for _ = 1, budget do
        local fl = table.remove(Almanach.otherQueue, 1)
        if fl == nil then break end
        local e = lightFieldState(fieldOf(fl), fs)
        if e ~= nil then
            e.farmlandId = fl.id
            e.id = fl.name or tostring(fl.id)
            Almanach.otherCache[fl.id] = e
        end
    end
    local out = arr()
    for id, e in pairs(Almanach.otherCache) do
        local fl = g_farmlandManager.farmlands and g_farmlandManager.farmlands[id]
        if fl == nil or fl.farmId ~= farmId then out[#out + 1] = e end -- a field bought since the last pass lives in `fields` now
    end
    table.sort(out, function(a, b) return a.farmlandId < b.farmlandId end)
    return out
end

-- Farmlands without a Field object (plantations). The map screen of the game colours them by crop and growth although they are not
-- "fields" for the engine, so neither `fieldshapes` nor `fields` knows them. Read: a grid of PLANT_STEP metres over the terrain; only the
-- points whose farmland has no field are sampled (FieldState, up to 5 points per cell because plantation rows leave gaps). Every pass is
-- time-boxed (4 ms in play, 150 ms during the Start prefill). When the grid is done only the known cells are re-read, and the grid is
-- walked again every 10 minutes to find new plantings, grass cells included.
Almanach.PLANT_STEP = 16
Almanach.PLANT_PREFILL_BUDGET = 5 -- seconds: the whole grid at Start, hidden by the freeze
local PLANT_OFFSETS = { { 0, 0 }, { -4, -4 }, { 4, 4 }, { -4, 4 }, { 4, -4 } }
local PLANT_MAX_CELLS = 12000

-- `fid`: a sample point that falls on ANOTHER farmland (a neighbouring field 4 m away) must not count
local function plantRead(P, x, z, fid)
    local ok = pcall(function() P.fs:update(x, z) end)
    if not ok or P.fs.isValid == false then return nil end
    local at = num(P.fs.farmlandId)
    if fid ~= nil and at ~= nil and at ~= fid then return 0, 0 end
    local fr = num(P.fs.fruitTypeIndex)
    if fr ~= nil and fr > 0 then return fr, num(P.fs.growthState) or 0 end
    return 0, 0
end

-- natural grass / meadow covers most farmlands without a field: it is not a plantation and is not worth drawing (nor re-reading)
local PLANT_IGNORED = { GRASS = true, MEADOW = true }
local function plantIgnored(P, fr)
    local v = P.ignored[fr]
    if v == nil then
        local ft = g_fruitTypeManager and call(g_fruitTypeManager, "getFruitTypeByIndex", fr)
        v = type(ft) == "table" and PLANT_IGNORED[ft.name] == true
        P.ignored[fr] = v
    end
    return v
end

-- first of the offsets that hits a plant; also returns the point that hit
local function plantSample(P, x, z, fid)
    for _, o in ipairs(PLANT_OFFSETS) do
        local fr, gs = plantRead(P, x + o[1], z + o[2], fid)
        if fr ~= nil and fr > 0 then return fr, gs, x + o[1], z + o[2] end
    end
    return 0, 0, x, z
end

local function plantFarmlandAt(P, x, z)
    local id = num(call(g_farmlandManager, "getFarmlandIdAtWorldPosition", x, z))
    if id ~= nil then return id end
    -- no direct lookup in this game version: the field state carries the farmland id
    local ok = pcall(function() P.fs:update(x, z) end)
    if ok and P.fs.isValid ~= false then return num(P.fs.farmlandId) end
    return nil
end

function Almanach:collectPlantations()
    if g_farmlandManager == nil or FieldState == nil then return nil end
    local P = Almanach.plant
    if P == nil then
        local T = num(g_currentMission and g_currentMission.terrainSize)
        if T == nil then return nil end
        local targets, nTarget, nAll = {}, 0, 0
        for _, fl in pairs(g_farmlandManager.farmlands or {}) do
            nAll = nAll + 1
            local field = fl.field
            if field == nil and g_fieldManager ~= nil and g_fieldManager.farmlandIdFieldMapping ~= nil then
                field = g_fieldManager.farmlandIdFieldMapping[fl.id]
            end
            if field == nil then targets[fl.id] = fl; nTarget = nTarget + 1 end
        end
        if nAll == 0 then return nil end -- farmlands not ready yet: retried on the next pass
        if nTarget == 0 then Almanach.plant = { none = true }; return nil end
        local n = math.floor(T / Almanach.PLANT_STEP)
        P = { T = T, n = n, idx = 0, targets = targets, cells = {}, list = {}, cursor = 0, fs = FieldState.new(),
              phase = "grid", dirty = true, lastWrite = -1000, rescanAt = nil, ignored = {}, seen = {}, idle = {} }
        Almanach.plant = P
    end
    if P.none then return nil end
    local step = Almanach.PLANT_STEP
    local t0 = Almanach.now() or 0
    local budget = Almanach.pfForceAll and Almanach.PLANT_PREFILL_BUDGET or 0.004
    local function timeUp() local t = Almanach.now(); return t ~= nil and (t - t0) > budget end
    local total = P.n * P.n
    if P.phase == "grid" then
        while P.idx < total do
            local i = P.idx
            local x = -P.T / 2 + ((i % P.n) + 0.5) * step
            local z = -P.T / 2 + (math.floor(i / P.n) + 0.5) * step
            local id = plantFarmlandAt(P, x, z)
            local known = P.cells[i] -- nil = never read, number = grass when it was read (its fruit index), table = followed cell
            if id ~= nil and P.targets[id] ~= nil and type(known) ~= "table" then
                local fr, gs, hx, hz = plantSample(P, x, z, id)
                local sn = P.seen[id]
                if sn == nil then sn = { cells = 0, fruit = {} }; P.seen[id] = sn end
                local grass = fr > 0 and plantIgnored(P, fr)
                local planted = fr > 0 and not grass
                if known == nil then
                    sn.cells = sn.cells + 1
                    if fr > 0 then sn.fruit[fr] = (sn.fruit[fr] or 0) + 1 end
                elseif planted then -- planted on grass since the last scan: no longer an idle cell
                    sn.fruit[known] = (sn.fruit[known] or 1) - 1
                    sn.fruit[fr] = (sn.fruit[fr] or 0) + 1
                    for k, xz in ipairs(P.idle[id] or {}) do
                        if xz[1] == x and xz[2] == z then table.remove(P.idle[id], k); break end
                    end
                end
                if known == nil and grass then
                    P.cells[i] = fr -- only read again by the next scan; kept as a position (the game paints the WHOLE parcel by its dominant crop)
                    local idl = P.idle[id]
                    if idl == nil then idl = {}; P.idle[id] = idl end
                    idl[#idl + 1] = { x, z }
                elseif known == nil or planted then
                    local c = { x = x, z = z, fid = id, fruit = fr, gs = gs, hx = hx, hz = hz }
                    P.cells[i] = c
                    P.list[#P.list + 1] = c
                    if fr > 0 then P.dirty = true end
                end
            end
            P.idx = i + 1
            if timeUp() then break end
        end
        if P.idx >= total then
            if not Almanach.pfForceAll and not P.doneWritten then
                print(string.format("[Almanach] plantations: grid complete in play, %d cells followed", #P.list))
            end
            P.phase = "refresh"; P.cursor = 0; P.rescanAt = t0 + 600; P.dirty = true
        end
    else
        -- known cells: one read each (at the point that hit last time), a full resample if the plant is gone
        local nList = #P.list
        while P.cursor < nList and nList > 0 do
            P.cursor = P.cursor + 1
            local c = P.list[P.cursor]
            local fr, gs = plantRead(P, c.hx, c.hz, c.fid)
            if fr == nil or fr == 0 then
                local f2, g2, hx, hz = plantSample(P, c.x, c.z, c.fid)
                fr, gs, c.hx, c.hz = f2, g2, hx, hz
            end
            if fr ~= c.fruit or gs ~= c.gs then c.fruit = fr; c.gs = gs; P.dirty = true end
            if timeUp() then break end
        end
        if P.cursor >= nList then
            P.cursor = 0
            if P.rescanAt ~= nil and t0 >= P.rescanAt then P.phase = "grid"; P.idx = 0 end
        end
    end
    if not P.dirty then return nil end
    local now = Almanach.now() or 0
    local finished = P.phase == "refresh" and not P.doneWritten
    if not finished and (now - P.lastWrite) < 8 then return nil end
    P.lastWrite = now
    if P.phase == "refresh" then P.doneWritten = true end
    P.dirty = false
    -- export: per farmland the cells that carry a plant; the dominant crop and growth state stand for the whole parcel
    local byFarm, order = {}, {}
    for _, c in ipairs(P.list) do
        if c.fruit > 0 then
            local g = byFarm[c.fid]
            if g == nil then g = { cells = {}, fruit = {}, gs = {} }; byFarm[c.fid] = g; order[#order + 1] = c.fid end
            g.cells[#g.cells + 1] = c
            g.fruit[c.fruit] = (g.fruit[c.fruit] or 0) + 1
        end
    end
    table.sort(order)
    local out, kept = arr(), 0
    for _, fid in ipairs(order) do
        local g = byFarm[fid]
        local fruit = modeOf(g.fruit)
        local gsCounts = {}
        for _, c in ipairs(g.cells) do
            if c.fruit == fruit then gsCounts[c.gs] = (gsCounts[c.gs] or 0) + 1 end
        end
        -- The game's map paints a whole farmland with its dominant crop, but the density map only shows the crop on part of it (coffee rows
        -- 62-71 % of the cells, grass between). When the crop covers at least 40 % of the parcel, every cell of the parcel is exported;
        -- below 25 % (a few stray plants in a yard) or under 8 cells the parcel is left out; in between only the crop cells.
        local seenN = (P.seen[fid] and P.seen[fid].cells) or #g.cells
        local share = #g.cells / math.max(seenN, 1)
        local flat = arr()
        local function put(x, z)
            if kept < PLANT_MAX_CELLS then
                flat[#flat + 1] = round(x, 0)
                flat[#flat + 1] = round(z, 0)
                kept = kept + 1
            end
        end
        if #g.cells >= 8 and share >= 0.25 then
            for _, c in ipairs(g.cells) do put(c.x, c.z) end
            if share >= 0.4 then
                for _, c in ipairs(P.list) do
                    if c.fid == fid and c.fruit == 0 then put(c.x, c.z) end -- gaps inside the parcel
                end
                for _, xz in ipairs(P.idle[fid] or {}) do put(xz[1], xz[2]) end
            end
        end
        local fl = P.targets[fid]
        if #flat > 0 then
        out[#out + 1] = { farmlandId = fid, id = fl and (fl.name or tostring(fid)) or tostring(fid), areaHa = fl and round(fl.areaInHa or 0, 2) or nil,
                          fruit = fruit, gs = modeOf(gsCounts), step = step, cells = flat }
        end
    end
    local mi = g_currentMission and g_currentMission.missionInfo
    -- per farmland without field: grid cells seen and crops found there (diagnostic: why is a parcel missing?)
    local seen = arr()
    local seenIds = {}
    for id in pairs(P.seen) do seenIds[#seenIds + 1] = id end
    table.sort(seenIds)
    for _, id in ipairs(seenIds) do
        local sn, fc = P.seen[id], {}
        for fr, n in pairs(sn.fruit) do fc[tostring(fr)] = n end
        seen[#seen + 1] = { id = id, cells = sn.cells, fruit = fc }
    end
    return { mapId = mi and mi.mapId or nil, step = step, scanned = P.phase == "refresh" or P.doneWritten == true, cellsRead = #P.list, seen = seen, farmlandsWithoutField = (function() local n = 0 for _ in pairs(P.targets) do n = n + 1 end return n end)(), plantations = out }
end

function Almanach:collectFarmlands()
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

function Almanach:collectPlaceables()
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

function Almanach:collectCatalog()
    local d = { fillTypes = arr(), fruitTypes = arr(), animalTypes = arr() }
    for _, ft in ipairs(g_fillTypeManager.fillTypes or {}) do
        if ft ~= nil and ft.index ~= nil and ft.name ~= "UNKNOWN" then
            d.fillTypes[#d.fillTypes + 1] = {
                name = ft.name, title = ft.title, index = ft.index,
                pricePerLiter = round(num(ft.pricePerLiter), 4),
                massPerLiter = num(ft.massPerLiter), -- t/l, not rounded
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

function Almanach:collectRules()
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
    d.mp = Almanach.role or Almanach.detectRole()
    if ProductionPoint ~= nil and type(ProductionPoint.PROD_STATUS) == "table" then
        local ps = {}
        for k, v in pairs(ProductionPoint.PROD_STATUS) do if type(k) == "string" and type(v) == "number" then ps[k] = v end end
        d.productionStatus = ps -- real values of the engine enum (read in game, to confirm the names used by the productions section)
    end
    d.bank = { present = bankPresent(), version = bankPresent() and bankModVersion() or nil }
    d.ads = { present = type(g_modIsLoaded) == "table" and g_modIsLoaded["FS25_AdvancedDamageSystem"] == true or false, version = adsModVersion() }
    local pf, source = Almanach.findPF()
    local info = { found = pf ~= nil, source = source, tries = Almanach.pf and Almanach.pf.tries or 0 }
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
        for kind, cand in pairs(Almanach.pfApi or {}) do api[kind] = cand[1] end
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

function Almanach:collectMpDiag()
    local role = Almanach.role or Almanach.detectRole()
    if not role.multiplayer then return nil end
    local mission = g_currentMission
    local farmId = myFarmId()
    Almanach.mpdiagPass = (Almanach.mpdiagPass or 0) + 1
    local mdi = type(mission.missionDynamicInfo) == "table" and mission.missionDynamicInfo or {}
    local d = {
        pass = Almanach.mpdiagPass,
        role = role,
        sessionS = round((num(mission.time) or 0) / 1000),
        farmId = farmId,
        flags = {
            g_server = g_server ~= nil, g_client = g_client ~= nil, g_dedicatedServer = g_dedicatedServer ~= nil,
            connectedToDedicatedServer = mission.connectedToDedicatedServer, isMultiplayer = mdi.isMultiplayer,
            isMasterUser = mission.isMasterUser, missionDynamicInfoKeys = (function() local k = arr(); for key in pairs(mdi) do if type(key) == "string" then k[#k + 1] = key end end; table.sort(k); return k end)(),
        },
        hooks = { moneyHits = Almanach.moneyHits or 0 },
    }
    local hl = arr()
    for _, h in ipairs(Almanach.hookLog or {}) do hl[#hl + 1] = h end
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
    local pf, pfSource = Almanach.findPF()
    local nSampled = 0
    for _ in pairs(Almanach.pfSampled or {}) do nSampled = nSampled + 1 end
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

function Almanach:collectProbe()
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
        local pf = Almanach.findPF()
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
