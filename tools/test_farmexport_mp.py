"""Off-game multiplayer-role test of mod/FS25_Almanach/Almanach.lua (v0.7 draft) with lupa and a small mocked engine.

Run:  ~/toolchains/lupaenv/bin/python -I tools/test_farmexport_mp.py

Covers only the role logic (dedicated server writes nothing, client / host / single, spectator without farm, the mpdiag section and its
stop after 20 passes, prefill on a client, money observer flag). The mock encodes MY ASSUMPTIONS about the engine flags
(getIsServer / getIsClient / g_dedicatedServer / missionDynamicInfo.isMultiplayer); only a real multiplayer session can confirm them.
"""
import json, os, shutil, sys, tempfile
from lupa import LuaRuntime

MOD = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "mod", "FS25_Almanach", "Almanach.lua")

MOCK = r'''
g_currentModName = "FS25_Almanach"
local listeners = {}
function addModEventListener(l) listeners[#listeners+1] = l end
function getUserProfileAppPath() return OUT end
function createFolder(p) os.execute("mkdir -p '" .. p .. "'") end
function getDate(f) return "2026-12-10T20:00:00" end
local _t = 0
function getTimeSec() _t = _t + 0.002; return _t end
function getWorldTranslation(n) return n*1.5, 10, n*2.5 end
local fts = { [1]={name="UNKNOWN",title="?",index=1}, [2]={name="WHEAT",title="Blé",index=2,massPerLiter=0.0008} }
g_fillTypeManager = { fillTypes = fts, getFillTypeNameByIndex = function(s,i) return fts[i] and fts[i].name end, getFillTypeByIndex = function(s,i) return fts[i] end }
g_fruitTypeManager = { getFruitTypeByIndex = function(s,i) return nil end, getFruitTypes = function() return {} end }
g_storeManager = { getItemByXMLFilename = function() return { categoryName = "tractorsM", price = 1, brandIndex = 1, name = "T" } end }
g_brandManager = { getBrandByIndex = function() return { title = "Marque" } end }
Utils = { isBitSet = function(v, b) return v == b end, appendedFunction = function(old, new) return function(...) local r = old(...); new(...); return r end end }
Mission00 = { onStartMission = function() end, loadMission00Finished = function() end }
FieldGroundType = { NONE = 0, PLOWED = 5 }
FruitType = { UNKNOWN = 0 }
Farm = {}
Farm.changeBalance = function(self, amount, mt) self.money = self.money + amount; return true end
theFarm = { farmId = 1, name = "Ferme", money = 1000, loan = 0, changeBalance = Farm.changeBalance, stats = { statistics = { workedHectares = { total = 1 } } } }
g_farmManager = { farms = { [1] = theFarm, [2] = { farmId = 2, name = "Autre", money = 5 } }, getFarmById = function(s, id) return s.farms[id] end }
DENSITY = false
FieldState = {}
FieldState.__index = FieldState
function FieldState.new() return setmetatable({ isValid = true, fruitTypeIndex = 0, groundType = 0 }, FieldState) end
function FieldState:update(x, z)
  if DENSITY then self.groundType = 5; self.fruitTypeIndex = 1 else self.groundType = 0; self.fruitTypeIndex = 0 end
end
local f1 = { areaHa = 2.5, getCenterOfFieldWorldPosition = function() return 100.5, 200.5 end,
  densityMapPolygon = { pointsX = {0,200,200,0}, pointsZ = {0,0,400,400} } }
g_farmlandManager = { farmlands = { [1] = { id = 1, name = "10", farmId = 1, areaInHa = 2.5, field = f1 }, [2] = { id = 2, name = "2", farmId = 0, areaInHa = 1, field = f1 } } }
local function veh(id, owner) return { rootNode = id, uniqueId = "v" .. id, ownerFarmId = owner, spec_motorized = {}, getName = function() return "T" .. id end } end
g_missionManager = { getMissions = function() return { { farmId = 1 }, { farmId = 2 } } end }
g_currentMission = {
  isMissionStarted = true, time = 60000,
  getFarmId = function() return FARMID end,
  getIsServer = function() return ISSERVER end,
  getIsClient = function() return true end,
  missionDynamicInfo = { isMultiplayer = MULTI, serverName = "Serveur test" },
  vehicleSystem = { vehicles = { veh(1, 1), veh(2, 2) } },
  -- object storage as a client receives it: one sample object per group + numObjects; the host holds every object
  placeableSystem = { placeables = { { ownerFarmId = 1, getUniqueId = function() return "os" end, getName = function() return "Hangar" end,
    spec_objectStorage = { capacity = 250, objectInfos = ISSERVER
      and { { numObjects = 3, objects = { { baleAttributes = { fillType = 2, fillLevel = 4000 } }, { baleAttributes = { fillType = 2, fillLevel = 4000 } }, { baleAttributes = { fillType = 2, fillLevel = 4000 } } } } }
      or { { numObjects = 50, objects = { { baleAttributes = { fillType = 2, fillLevel = 4000 } } } }, { numObjects = 7, objects = { {} } } } } } } },
  environment = { currentDay = 1, currentMonotonicDay = 1, dayTime = 0, currentHour = 8, currentMinute = 0, currentPeriod = 1, currentDayInPeriod = 1, currentYear = 1, daysPerPeriod = 1 },
}
if DEDICATED then g_dedicatedServer = {} end
dofile(MODPATH)
-- n x dt ms of play, in frames of 100 ms (one section at most runs per frame)
function runUpdates(n, dt) for i = 1, n * dt / 100 do for _, l in ipairs(listeners) do if l.update then l:update(100) end end end end
for _, l in ipairs(listeners) do if l.loadMap then l:loadMap("x") end end
'''


def scenario(name, farm_id=1, is_server=True, multi=False, dedicated=False):
    out = tempfile.mkdtemp(prefix="femp_")
    lua = LuaRuntime(unpack_returned_tuples=True)
    g = lua.globals()
    g.OUT = out + "/"; g.MODPATH = MOD
    g.FARMID = farm_id; g.ISSERVER = is_server; g.MULTI = multi; g.DEDICATED = dedicated
    lua.execute(MOCK)
    return lua, out


def files(out):
    d = out + "/modSettings/FS25_Almanach/"
    return sorted(os.listdir(d)) if os.path.isdir(d) else []


def rd(out, n):
    return json.load(open(out + "/modSettings/FS25_Almanach/" + n + ".json"))


ok = True
def check(label, cond):
    global ok
    print(("  ok   " if cond else "  FAIL ") + label)
    ok = ok and bool(cond)


print("dedicated server")
lua, out = scenario("ded", is_server=True, multi=True, dedicated=True)
lua.execute("Mission00.loadMission00Finished(); Mission00.onStartMission(); runUpdates(40, 3000)")
check("role detected, export disabled", lua.eval("Almanach.role.name") == "dedicated" and lua.eval("Almanach.disabled") is True)
check("nothing written, no folder created", files(out) == [] and not os.path.isdir(out + "/modSettings"))
check("money observer not installed", lua.eval("Almanach.origChangeBalance") is None)
shutil.rmtree(out)

print("client (joined a dedicated server), density maps not arrived yet")
lua, out = scenario("cli", is_server=False, multi=True)
lua.execute("Mission00.loadMission00Finished(); Mission00.onStartMission(); runUpdates(11, 3000)")  # 33 s: first mpdiag pass
fs = files(out)
check("role = client", lua.eval("Almanach.role.name") == "client")
check("normal sections + mpdiag written", {"farm.json", "vehicles.json", "fields.json", "mpdiag.json", "status.json"} <= set(fs))
farm = rd(out, "farm")
check("header carries the role, farm data carries mp info", farm["role"] == "client" and farm["data"]["mp"]["role"] == "client" and farm["data"]["mp"]["serverName"] == "Serveur test")
check("prefill does not force-read on a client", lua.eval("Almanach.pfForceAll") is False and lua.eval("Almanach.pfPrefilled") is None)
md = rd(out, "mpdiag")["data"]
check("mpdiag pass 1: visible vehicles are only mine (1 of 2)", md["pass"] == 2 and md["visible"]["vehicles"] == {"total": 2, "mine": 1, "motorized": 1, "withAdsSpec": 0, "withAdsCondition": 0})
check("mpdiag: farms listed, mine flagged", [f["isMine"] for f in md["farms"]] == [True, False] and md["farmId"] == 1)
check("mpdiag: contracts mine/total", md["visible"]["contracts"] == {"total": 2, "mine": 1})
check("mpdiag: density empty before the maps arrive", md["density"]["mine"]["points"] > 0 and md["density"]["mine"]["pointsWithGroundType"] == 0 and md["density"]["mine"]["pointsWithCrop"] == 0)
check("mpdiag: hooks logged both prefill phases", [h["phase"] for h in md["hooks"]["prefill"]] == ["loaded", "start"])
check("mpdiag: raw flags exported", md["flags"]["isMultiplayer"] is True and md["flags"]["g_dedicatedServer"] is False)
lua.execute("DENSITY = true; runUpdates(11, 3000)")
md2 = rd(out, "mpdiag")["data"]
check("mpdiag pass 2: density share grows after the maps arrive", md2["pass"] == 3 and md2["density"]["mine"]["pointsWithGroundType"] == md2["density"]["mine"]["points"] > 0)
fin = rd(out, "finances")["data"]
check("finances: money hook never fired on a client -> session totals flagged as not observed", fin["session"]["observed"] is False)
lua.execute("Farm.changeBalance(theFarm, 500, { statistic = 'harvestIncome' }); runUpdates(3, 3000)")
check("finances: one movement seen by a client does not make the totals reliable", rd(out, "finances")["data"]["session"]["observed"] is False)
so = [s for s in rd(out, "storage")["data"]["silos"] if s["kind"] == "objectStorage"][0]
check("storage: 50 identical bales sent as one sample count for 50; an unreadable group still takes its 7 places", so["contents"] == [{"fillType": "WHEAT", "title": "Blé", "level": 200000, "count": 50}] and so["stored"] == 57)
lua.execute("runUpdates(60, 3000)")  # 180 s more, 20 passes at most
lua.execute("runUpdates(300, 3000)")
check("mpdiag stops: 1 pass at prefill + 20 timed passes", lua.eval("Almanach.mpdiagPass") == 21)
check("rules carries the role", rd(out, "rules")["data"]["mp"]["name"] == "client")
shutil.rmtree(out)

print("host (listen server)")
lua, out = scenario("host", is_server=True, multi=True)
lua.execute("Mission00.loadMission00Finished(); Mission00.onStartMission(); runUpdates(11, 3000)")
check("role = host, prefill forced as in single player", lua.eval("Almanach.role.name") == "host" and lua.eval("Almanach.prefilled") is True)
check("mpdiag written on the host too (to compare with the client)", "mpdiag.json" in files(out))
check("finances: observed on the server side", rd(out, "finances")["data"]["session"]["observed"] is True)
so = [s for s in rd(out, "storage")["data"]["silos"] if s["kind"] == "objectStorage"][0]
check("storage: the host counts its real objects, not multiplied", so["contents"][0]["count"] == 3 and so["contents"][0]["level"] == 12000 and so["stored"] == 3)
shutil.rmtree(out)

print("single player")
lua, out = scenario("sp", is_server=True, multi=False)
lua.execute("Mission00.loadMission00Finished(); Mission00.onStartMission(); runUpdates(40, 3000)")
check("role = single, no mpdiag file", lua.eval("Almanach.role.name") == "single" and "mpdiag.json" not in files(out))
check("normal sections still written", {"farm.json", "vehicles.json", "fields.json"} <= set(files(out)))
shutil.rmtree(out)

print("spectator (farm id 0) on a client")
lua, out = scenario("spec", farm_id=0, is_server=False, multi=True)
lua.execute("Mission00.loadMission00Finished(); Mission00.onStartMission(); runUpdates(40, 3000)")
fs = set(files(out))
check("only heartbeat / rules / diagnostic / status written", fs == {"farm.json", "rules.json", "mpdiag.json", "status.json"})
check("farm.json says the player has no farm", rd(out, "farm")["data"]["mp"]["hasFarm"] is False)
shutil.rmtree(out)

print("ALL OK" if ok else "FAILURES")
sys.exit(0 if ok else 1)
