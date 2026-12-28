"""Off-game test of mod/FS25_Almanach/Almanach.lua with lupa and a mocked FS25 engine.

Run (lupa venv lives in the scratch dir, never in the repo):
    ~/.hermes/cache/scratch/lupaenv/bin/python -I tools/test_farmexport.py

Only checks that each section runs against the API shapes read in the GIANTS script dump,
and that the JSON is valid. It cannot prove the real engine matches the mock.
"""
import json, os, sys, tempfile
from lupa import LuaRuntime

MOD = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "mod", "FS25_Almanach", "Almanach.lua")
out = tempfile.mkdtemp(prefix="fe_")
lua = LuaRuntime(unpack_returned_tuples=True)
lua.globals().OUT = out + "/"

mock = r'''
g_currentModName = "FS25_Almanach"
local listeners = {}
function addModEventListener(l) listeners[#listeners+1] = l end
function getUserProfileAppPath() return OUT end
function createFolder(p) os.execute("mkdir -p '" .. p .. "'") end
function getDate(f) return "2026-12-06T20:00:00" end
local _t = 0
CLOCK_STEP = 0.00002 -- seconds per clock read: the time budgets (4 ms / 150 ms) are counted in clock reads here
function getTimeSec() _t = _t + CLOCK_STEP; return _t end
function getWorldTranslation(n) return n*1.5, 10, n*2.5 end
MathUtil = { round = function(v) return math.floor(v+0.5) end }
Utils = { isBitSet = function(v, b) return v == b end, appendedFunction = function(old, new) return function(...) local r = old(...); new(...); return r end end }
Mission00 = { onStartMission = function() end, loadMission00Finished = function() end }

WeatherType = { SUN=1, RAIN=2, CLOUDY=3, SNOW=4 }
AnimalType = { COW=1, PIG=2, CHICKEN=3 }
FieldGroundType = { NONE=0, STUBBLE_TILLAGE=1, PLOWED=5 }
FruitType = { UNKNOWN = 0 }
VehiclePropertyState = { OWNED=1, LEASED=2, MISSION=3 }

-- fill types
local fts = { [1]={name="UNKNOWN",title="?"}, [2]={name="DIESEL",title="Diesel"}, [3]={name="WHEAT",title="Blé \"test\"", pricePerLiter=0.3, massPerLiter=0.0008, economy={factors={1,1,1,1,1.2,1,1,1,1,1,1,1}}},
  [4]={name="WATER",title="Eau"}, [5]={name="STRAW",title="Paille"}, [6]={name="MILK",title="Lait"}, [7]={name="DEF",title="AdBlue"}, [8]={name="SILAGE",title="Ensilage"}, [9]={name="CHAFF",title="Hachis"}, [10]={name="MANURE",title="Fumier"},
  [11]={name="SUNFLOWER",title="Tournesol", massPerLiter=0.00035}, [12]={name="CANOLA",title="Colza", massPerLiter=0.0006123} }
for i,f in ipairs(fts) do f.index = i end
g_fillTypeManager = {
  fillTypes = fts,
  getFillTypeNameByIndex = function(s,i) return fts[i] and fts[i].name end,
  getFillTypeByIndex = function(s,i) return fts[i] end,
  getFillTypeIndexByName = function(s,n) for i,f in ipairs(fts) do if f.name==n then return i end end end,
  getFillTypeByName = function(s,n) for i,f in ipairs(fts) do if f.name==n then return f end end end,
}
g_storeManager = { getItemByXMLFilename = function(s,x) return {categoryName="tractorsM", price=100000, brandIndex=1, name="8R 410"} end }
g_brandManager = { getBrandByIndex = function(s,i) return {title="John Deere"} end }

-- farm + money observer
MoneyType = { HARVEST = {statistic="harvestIncome", id=1}, FUEL = {statistic="purchaseFuel", id=2} }
Farm = {}
Farm.changeBalance = function(self, amount, moneyType) self.money = self.money + amount; return true end
local theFarm = { farmId=1, name="Ferme", money=123456.5, loan=5000, changeBalance=Farm.changeBalance,
  stats = { statistics = { workedHectares = {total=12.5, session=1.5}, fuelUsage = {total=300, session=20} }, finances = { harvestIncome = 4000 } } }
g_farmManager = { getFarmById = function(s,id) return theFarm end }

BunkerSilo = { STATE_FILL=0, STATE_CLOSED=1, STATE_DRAIN=2, STATE_FERMENTED=3 }
ProductionPoint = { PROD_STATUS={INACTIVE=0, RUNNING=1, MISSING_INPUTS=2, NO_OUTPUT_SPACE=3}, OUTPUT_MODE={KEEP=0, DIRECT_SELL=1, AUTO_DELIVER=2} }
Bale = { }
Bale.__index = Bale
function Bale:isa(c) return c == Bale end
SellingStation = { PRICE_GREAT_DEMAND=1, PRICE_CLIMBING=2, PRICE_FALLING=3 }
SellingStation.__index = SellingStation
function SellingStation:isa(c) return c == SellingStation end
EconomyManager = { getPriceMultiplier = function() return 1.5 end }
FarmlandManager = { NO_OWNER_FARM_ID = 0 }

-- vehicles
local function veh(n, motor)
  local v = { rootNode=n, uniqueId="veh"..n, ownerFarmId=1, configFileName="x.xml", operatingTime=7200000, age=3, price=90000, propertyState=1, finishedLoading=true, typeName="tractor",
    getName=function() return "Tracteur "..n end, getFullName=function() return "John Deere 8R "..n end,
    getLastSpeed=function() return 12.34 end,
    getIsMotorStarted=function() return true end, getIsAIActive=function() return n==2 end, getIsEntered=function() return n==1 end,
    getIsTurnedOn=function() return false end,
    getDamageAmount=function() return 0.1234 end, getWearTotalAmount=function() return 0.5 end, getDirtAmount=function() return 0.25 end,
    getPrice=function() return 95000 end, getSellPrice=function() return 60000.4 end, getRepairPrice=function() return 1200 end,
    getDailyUpkeep=function() return 35.5 end, getTotalMass=function() return 12.5 end,
    spec_fillUnit={ fillUnits={ {fillType=2, fillLevel=200.55, capacity=400}, {fillType=4, fillLevel=1, capacity=2}, {fillType=7, fillLevel=10, capacity=20}, {fillType=3, fillLevel=0, capacity=5000} } } }
  if motor then
    v.spec_motorized = { smoothedLoadPercentage=0.6, lastFuelUsageDisplay=14.2, lastDefUsage=0.1, motorTemperature={value=85},
       motor={ peakMotorPower=300, peakMotorTorque=1500, getLastRealMotorRpm=function() return 1800 end, getMaxRpm=function() return 2300 end } }
  end
  return v
end
local v1, v2 = veh(1,true), veh(2,false)
-- Advanced Damage System: v1 = 0.9.x shape (stage/isActive), v2 left without ADS (implement, engine damage kept)
v1.spec_AdvancedDamageSystem = { conditionLevel = 0.62 }
v1.getIsADSExcluded = function() return false end
v1.getConditionLevel = function() return 0.62 end
v1.getCurrentStatus = function() return "ads_spec_state_ready" end
v1.getActiveBreakdowns = function() return { ["engine_overheat"] = { stage = 2, isVisible = true, isActive = true }, ["hidden_one"] = { stage = 1, isVisible = false, isActive = true } } end
-- 0.12.x shape (breakdownProgress, no stage), excluded electric vehicle
local v3 = veh(3,true)
v3.spec_AdvancedDamageSystem = {}
v3.getIsADSExcluded = function() return true end
v3.getConditionLevel = function() return 1.0 end
v3.getCurrentStatus = function() return "ads_spec_state_broken" end
v3.getActiveBreakdowns = function() return { ["battery_weak"] = { breakdownProgress = 0.456, isVisible = true } } end
g_modIsLoaded = { FS25_AdvancedDamageSystem = true }
g_modManager = { getModByName = function(s, n) if n == "FS25_AdvancedDamageSystem" then return { version = "0.12.2.2" } end end }
v2.rootVehicle = v1
v1.spec_attacherJoints = {}
v1.getAttachedImplements = function() return { { object = v2 } } end
local pallet = veh(3,false); pallet.isPallet = true; pallet.spec_fillUnit = { fillUnits = { {fillType=3, fillLevel=500, capacity=1000} } }
local foreign = veh(4,true); foreign.ownerFarmId = 2

local function storage(cap, levels) return { capacity=cap, fillLevels=levels, ownerFarmId=1 } end
local function plc(t) t.ownerFarmId = 1; t.getName = t.getName or function() return "Place" end
  t.getUniqueId = function() return "pid" .. tostring(t) end; t.getDailyUpkeep=function() return 10 end; t.getSellPrice=function() return 5000 end; t.getPrice=function() return 8000 end; t.typeName="silo"; return t end

local silo = plc{ getName=function() return "Silo A" end, spec_silo={ storages={ storage(100000, {[3]=5000.4,[2]=0}) } } }
local ext  = plc{ getName=function() return "Ext" end, spec_siloExtension={ storage={ capacities={[3]=2000}, fillLevels={[3]=10} } } }
local bunk = plc{ getName=function() return "Bunker" end, spec_bunkerSilo={ bunkerSilo={ state=BunkerSilo.STATE_CLOSED, fillLevel=40000, inputFillType=9, outputFillType=8, compactedPercent=90, fermentingPercent=0.4 } } }
local heap = plc{ getName=function() return "Heap" end, spec_manureHeap={ manureHeap={ capacity=10000, fillLevels={[10]=1234} } } }
local ostore = plc{ getName=function() return "Hangar balles" end, spec_objectStorage={ capacity=250, objectInfos={ { objects={ {baleAttributes={fillType=3, fillLevel=4000}}, {baleAttributes={fillType=3, fillLevel=4000}} } } } } }

local clusterMt = {}
g_i18n = { getText = function(_, key) return key == "ui_horseHealth" and "Santé" or key end }
local function cluster(id, n, h)
  return { id=id, numAnimals=n, health=h, age=12, subTypeIndex=2, isPregnant=false, reproduction=0.4, visual={x=1},
    getName=function() return "Marguerite" end, getNumAnimals=function(s) return s.numAnimals end, getAge=function() return 14 end,
    getSubTypeIndex=function() return 2 end, getSellPrice=function() return 1800 end, getDirtFactor=function() return 0.2 end,
    addInfos=function(s, t) t[#t+1] = {title="Âge", text="14 mois"}; t[#t+1] = {title="Santé", value=h, valueText=h.." %", ratio=h/100} end }
end
local husb = plc{ getName=function() return "Étable" end, spec_husbandry={}, 
  spec_husbandryAnimals={ maxNumOfAnimals=20, clusterSystem={ getClusters=function() return { cluster(1,5,80), cluster(2,3,60) } end } },
  getAnimalTypeIndex=function() return 1 end,
  getNumOfAnimals=function() return 8 end, getMaxNumOfAnimals=function() return 20 end,
  getHusbandryCapacity=function(s,i) if i==4 or i==6 then return 1000 end return 0 end,
  getHusbandryFillLevel=function(s,i) return 250.5 end,
  getGlobalProductionFactor=function() return 0.9 end, getProductionFactor=function() return 0.8 end,
  getTotalFood=function() return 300 end, getFoodCapacity=function() return 1000 end,
  getFoodLitersPerHour=function() return 100 end, spec_husbandryWater={ litersPerHour=40 },
  spec_husbandryStraw={ inputLitersPerHour=10, outputLitersPerHour=6 }, spec_husbandryLiquidManure={ litersPerHour=15 },
  getFoodInfos=function() return { {title="RTM (50%)", value=100, capacity=500, ratio=0.2} } end,
  getConditionInfos=function() return { {title="Productivité", value=0.72, ratio=0.72, valueText="72 %"}, {title="Lait", value=250, ratio=0.25, invertedBar=true} } end }
local prod = plc{ getName=function() return "Scierie" end, spec_productionPoint={ productionPoint={ getName=function() return "Scierie PP" end,
     productions={ {id="a", name="Planches", status=1, cyclesPerMonth=60, costsPerActiveHour=5, inputs={{type=3, amount=10}}, outputs={{type=3, amount=5}} },
       {id="b", name="Sans entree", status=2, cyclesPerMonth=60, costsPerActiveHour=5, inputs={{type=3, amount=10}}, outputs={{type=3, amount=5}} },
       {id="c", name="Sortie pleine", status=3, cyclesPerMonth=60, costsPerActiveHour=5, inputs={{type=3, amount=10}}, outputs={{type=3, amount=5}} },
       {id="d", name="Desactivee", status=0, cyclesPerMonth=60, costsPerActiveHour=5, inputs={{type=3, amount=10}}, outputs={{type=3, amount=5}} } },
     inputFillTypeIds={[3]=true}, outputFillTypeIdsArray={3}, activeProductions={1}, productionCostsToClaim=12.3,
     getFillLevel=function() return 10.2 end, getCapacity=function() return 100 end, getOutputDistributionMode=function() return 1 end } } }

local station = setmetatable({ isSellingPoint=true, acceptedFillTypes={[3]=true}, owningPlaceable=silo,
   getName=function() return "Moulin" end, getEffectiveFillTypePrice=function() return 0.52341 end, getCurrentPricingTrend=function() return 2 end }, SellingStation)
local bale = setmetatable({ ownerFarmId=1, fillType=3, fillLevel=4000, getIsFermenting=function() return false end }, Bale)

local mission1 = { farmId=1, status=2, getUniqueId=function() return "m1" end, getMissionTypeName=function() return "harvestMission" end, getTitle=function() return "Moisson" end,
  getIsInProgress=function() return true end, getIsFinished=function() return false end, getReward=function() return 8000 end, getReimbursement=function() return 0 end,
  getVehicleCosts=function() return 500 end, getActualVehicleCosts=function() return 0 end, getTotalReward=function() return 7500 end, completion=0.35, getMinutesLeft=function() return 1200 end, field={ farmland={id=1} } }

g_currentMission = {
  isMissionStarted = true, time = 123456,
  animalFoodSystem = { getAnimalFood = function(s, idx) if idx ~= 1 then return nil end
    return { consumptionType = "PARALLEL", groups = { { eatWeight = 0.5, productionWeight = 0.5 }, { eatWeight = 0.25, productionWeight = 0.25 } } } end },
  getFarmId = function() return 1 end,
  environment = { currentDay=12, currentMonotonicDay=40, dayTime=3600000*8, currentHour=8, currentMinute=30, currentPeriod=3, currentDayInPeriod=2, currentYear=1, daysPerPeriod=3, isSunOn=true,
     getPeriodFromDay=function(s,d) return 3 end, getDayInPeriodFromDay=function(s,d) return 2 end,
     weather = { getCurrentTemperature=function() return 12.345 end, getRainFallScale=function() return 0 end, getIsRaining=function() return false end,
                 getGroundWetness=function() return 0.2 end, getCurrentWindSpeed=function() return 3 end,
                 forecast = { getCurrentWeather=function() return {forecastType=1, temperature=12, windSpeed=3, windDirection=100} end,
                              getHourlyForecast=function(s,i) if i > 23 then return nil end return {forecastType=3, temperature=10+i, windSpeed=2, windDirection=90, time=3600000*(8+i)} end,
                              getDailyForecast=function(s,i) return {forecastType=2, highTemperature=15, lowTemperature=5, windSpeed=4, windDirection=200, day=12+i} end } } },
  missionInfo = { savegameDirectory="x/savegame5", savegameIndex=5, mapTitle="DEUTSCHLAND", mapId="FS25_Deutschland", baseDirectory="C:/Users/me/mods/FS25_Deutschland.zip/", mapXMLFilename="maps/config/Deutschland.xml", timeScale=5, economicDifficulty=2, plowingRequiredEnabled=true, weedsEnabled=true },
  vehicleSystem = { vehicles = { v1, v2, v3, pallet, foreign } },
  placeableSystem = { placeables = { silo, ext, bunk, heap, ostore, husb, prod } },
  -- keyed by object, as in the game: ipairs sees nothing here
  itemSystem = { itemsToSave = { [bale] = { item = bale } } },
  storageSystem = { getUnloadingStations = function() return { station } end },
  economyManager = { greatDemands = { { sellStation = station, fillTypeIndex = 3, demandMultiplier = 1.4, demandDuration = 12, isRunning = true, label = "x" } } },
  animalSystem = { getTypeByIndex = function(s,i) return {name="COW"} end, getSubTypeByIndex = function(s,i) return {name="COW_HOLSTEIN"} end },
}
-- field contracts: getFieldCompletion() behaves like AbstractFieldMission (lazy, initializeModifier only builds the partitions when
-- a completionModifier exists, flag set for good, line 472 throws when the partitions are missing)
local function fieldMission(id, withModifier, partitions)
  local m = { farmId=1, status=1, getUniqueId=function() return id end, getMissionTypeName=function() return "harvestMission" end, getTitle=function() return id end,
    getIsInProgress=function() return false end, getIsFinished=function() return false end, getReward=function() return 100 end, getReimbursement=function() return 0 end,
    getVehicleCosts=function() return 0 end, getActualVehicleCosts=function() return 0 end, getTotalReward=function() return 100 end, getMinutesLeft=function() return 60 end,
    field={ farmland={id=2} }, completionModifier = withModifier and {} or nil, completionPartitions = partitions, engineErrors = 0, getterCalls = 0,
    completion = withModifier and 0.5 or 0 } -- refreshed by the server's updateTick, sent to the clients
  m.getFieldCompletion = function(self)
    if not self.isFieldCompletionInitialized then
      if self.completionModifier ~= nil then self.completionPartitions = { { wasCalculated=false } } end
      self.isFieldCompletionInitialized = true
    end
    local ok = pcall(function() local part = self.completionPartitions[1]; part.wasCalculated = true end)
    if not ok then self.engineErrors = self.engineErrors + 1; error("AbstractFieldMission.lua:472: attempt to index nil with number") end
    return 0.5
  end
  m.getCompletion = function(self) self.getterCalls = self.getterCalls + 1; return self:getFieldCompletion() / 1 end
  return m
end
missionNotStarted = fieldMission("m_idle", false, nil)
missionStarted    = fieldMission("m_run", true, nil)
missionRunning    = fieldMission("m_run2", true, { { wasCalculated=true } })
missionLateClient = fieldMission("m_late", false, nil) -- joined after the start: no modifier here, the completion comes from the server
missionLateClient.completion = 0.42
g_missionManager = { getMissions = function() return { mission1, missionNotStarted, missionStarted, missionRunning, missionLateClient } end }
g_currentMission.fieldGroundSystem = { getMaxValue = function(s, v) return ({[1]=3,[2]=2,[3]=1,[4]=3})[v] end }
FieldDensityMap = { SPRAY_LEVEL = 1, LIME_LEVEL = 2, PLOW_LEVEL = 3, STONE_LEVEL = 4, TOTAL = "x" }
Platform = { gameplay = { useLimeCounter = true, usePlowCounter = true } }
-- Precision Farming mock: only reachable through the mod environment (like the real thing), not as a plain global
local pfEnv = { g_precisionFarming = {
  nitrogenMap = { maxValue=44, sizeX=1024, sizeY=1024, bitVectorMap=7, getMinMaxValue=function() return 0, 220 end,
                  getLevelAtWorldPos=function(s,x,z) return 20 end, getNitrogenValueFromInternalValue=function(s,v) return v*5 end },
  pHMap = { maxValue=14, getMinMaxValue=function() return 5, 7.5 end,
            getPhValueAtWorldPos=function(s,x,z) return 6.4 end },
  soilMap = { getTypeIndexAtWorldPos=function(s,x,z) return 2 end } } }
pfEnv.g_precisionFarming.coverMap = { getFarmlandSampleState = function(s, id) return id == 1 and 0.75 or 0 end }
pfEnv.g_precisionFarming.yieldMap = { bitVectorMap = 8 }
pfEnv.g_precisionFarming.farmlandStatistics = { statisticsByFarmland = { [1] = {
  periodCounter = { usedFuel = 96.456, yield = 31200, usedSeeds = 330, label = "x" },
  totalCounter = { usedFuel = 455, yield = 148600, subsidies = 2400 } } } }
pfEnv.g_precisionFarming.seedRateMap = { bitVectorMap = 9, getSeedRateAtWorldPosition = function(s, x, z) return 2 end }
function getBitVectorMapPoint(id, x, z, ch, n) return id end
g_currentMission_terrainSize = 2048
FS25_precisionFarming = pfEnv
g_modIsLoaded = { FS25_ChangeLiter2Tonnes = true, FS25_AdvancedDamageSystem = true, FS25_BankCredit = true }
-- "Bank And Credit" (FS25_BankCredit 1.1.0.1) manager, same field names as in its sources (scripts/*.lua)
g_time = 1000000
local bankLoans = {
  { id=2, farmId=1, type=3, amount=100000, restAmount=40000, interestRate=8.5, riskLevel=1, duration=0, restDuration=0, dscr=2.1, ltv=0.3, paidOff=false, createdDay=5, monthlyPayment=0 },
  { id=1, farmId=1, type=1, amount=200000, restAmount=150000.456, interestRate=3.75, riskLevel=2, duration=60, restDuration=44, dscr=1.4, ltv=0.55, paidOff=false, createdDay=2, monthlyPayment=3660.5 },
  { id=3, farmId=1, type=2, amount=50000, restAmount=0, interestRate=4.5, riskLevel=3, duration=12, restDuration=0, dscr=math.huge, ltv=0.8, paidOff=true, createdDay=1, monthlyPayment=187.5 },
  { id=4, farmId=2, type=1, amount=999999, restAmount=999999, interestRate=3, riskLevel=1, duration=12, restDuration=12, dscr=1, ltv=1, paidOff=false, createdDay=1, monthlyPayment=1 },
}
local bankRates = { currentRate = 3.5, trend = 2, trendMonthsRemaining = 3, rateHistory = { {year=1, rate=3.25}, {year=1, rate=3.5} } }
function bankRates:getRateForRiskAndType(risk, lt) return self.currentRate + ({0, 0.75, 2, 5})[risk] + ({0, 0.75, 5})[lt] end
local bankLedger = { equity=500000, initialCapital=500000, totalInterestEarned=1234.5, totalOutstanding=390000, portfolioByRisk={100000, 200000, 90000, 0} }
local bankSvc = { getTotalCapacity=function() return 3000000 end, getAvailableCapacity=function() return 2000000 end, getConcentrationLimit=function() return 750000 end,
  getLossProvision=function() return 4000 end, getCoverageRatio=function() return 125 end }
local bankCredit = { getLiquidatedAssets=function() return 800000 end, getBorrowerLimit=function() return 600000 end, getEffectiveLimit=function() return 450000 end }
local bankIncome = { getSafeAvgIncome=function() return 52000 end, hasHistory=function() return true end }
BANK_LIST = { bankLoans[1], bankLoans[2], bankLoans[3] } -- the repository hands out its own list
local bankRepo = { getByFarm=function(s, id) if id == 1 then return BANK_LIST end return {} end }
local bankAnnual = { data = { [1] = { [1] = { interestPaid=900, principalPaid=8000, loansOpened=2, loansClosed=1 } } } }
BANK_MANAGER = { rateModel=bankRates, ledger=bankLedger, bankService=bankSvc, creditService=bankCredit, incomeTracker=bankIncome, repository=bankRepo, annualReport=bankAnnual }
FS25_ChangeLiter2Tonnes = { LiterInTonnenSettings = { pricePerTonne = true } }
g_modManager = { getMods = function() return { { modName = "FS25_precisionFarming" } } end, getModByName = function(s, n) if n == "FS25_AdvancedDamageSystem" then return { version = "0.12.2.2" } elseif n == "FS25_BankCredit" then return { version = "1.1.0.1" } elseif n == "FS25_Deutschland" then return { modFile = "C:/Users/me/mods/FS25_Deutschland.zip" } end end }
g_currentMission.bankManager = BANK_MANAGER
g_currentMission.terrainSize = 2048
function getAppBasePath() return "C:\\Games\\FS25\\" end
g_mapManager = { getMapDataByMapId = function(s, id) return { baseDirectory = "C:/Users/me/mods/FS25_Deutschland.zip/", mapXMLFilename = "maps/config/Deutschland.xml", customEnvironment = "FS25_Deutschland" } end }
function loadXMLFile(name, path) if path == "C:/Users/me/mods/FS25_Deutschland.zip/maps/config/Deutschland.xml" then return 7 end return 0 end
function getXMLString(h, key) if h == 7 and key == "map#imageFilename" then return "maps/overview.png" end end
function getXMLInt(h, key) if h == 7 and key == "map#width" then return 2048 end end
function delete(h) end
g_currentMission.bankSettings = { initialCapital=500000, leverageRatio=6, dynamicRate=true, baseInterestRate=3.5, earlyRepaymentPenalty=1.5 }

g_fruitTypeManager = {
  getFruitTypeByIndex = function(s,i) return { name=(i == 26 and "MEADOW" or "WHEAT"), index=1, fillType={title="Blé"}, numGrowthStates=8, plantsWeed=false, defaultMapColor={0.6172,0.4072,0.0782,1}, minHarvestingGrowthState=7, maxHarvestingGrowthState=8, literPerSqm=0.9,
     getIsHarvestReady=function(s,g) return g>=7 end, getIsWithered=function() return false end, getIsCut=function() return false end } end,
  getFruitTypes = function() return { g_fruitTypeManager:getFruitTypeByIndex(1) } end }
FieldState = {}
FieldState.__index = FieldState
function FieldState.new() return setmetatable({ isValid=true, fruitTypeIndex=0, growthState=0, sprayLevel=0, limeLevel=0, plowLevel=0, stubbleShredLevel=0, rollerLevel=0, weedState=0, stoneLevel=0, waterLevel=0, sprayType=0, groundType=0 }, FieldState) end
function FieldState:update(x, z)
  FIELD_READS = (FIELD_READS or 0) + 1
  if x >= 700 and x <= 800 and z >= 700 and z <= 760 then
    -- coffee plantation (farmland 40, no Field object): rows leave gaps, the exact centre of a 16 m cell (x, z = 8 mod 16) is empty
    self.farmlandId = 40; self.groundType = 15
    if (x % 16 == 8) and (z % 16 == 8) then self.fruitTypeIndex = 0; self.growthState = 0 else self.fruitTypeIndex = 28; self.growthState = 5 end
    return
  end
  if x >= 600 and x <= 700 and z >= 500 and z <= 560 then self.farmlandId = 43; if x < 604 then self.fruitTypeIndex = 28; self.growthState = 5 else self.fruitTypeIndex = 26; self.growthState = 3 end return end
  if x >= 500 and x <= 596 and z >= 500 and z <= 560 then self.farmlandId = 44; if x < 548 then self.fruitTypeIndex = 28; self.growthState = 5 else self.fruitTypeIndex = 26; self.growthState = 3 end return end
  if x >= 300 and x <= 400 and z >= 300 and z <= 360 then self.farmlandId = 42; self.fruitTypeIndex = MEADOW_PLANTED and 28 or 26; self.growthState = 3; return end
  if x >= -300 and x <= -200 and z >= -300 and z <= -200 then self.farmlandId = 41; self.fruitTypeIndex = 0; self.growthState = 0; return end
  self.farmlandId = 0
  self.fruitTypeIndex = 1; self.growthState = 7; self.sprayLevel = 2; self.limeLevel = 3; self.plowLevel = 1; self.groundType = 5; self.weedState = 4 end
f1 = { areaHa=2.5, getCenterOfFieldWorldPosition=function() return 100.5, 200.5 end,
  densityMapPolygon={ pointsX={0,200,200,0}, pointsZ={0,0,400,400} }, fieldState = FieldState.new() }
g_farmlandManager = { farmlands = { [1]={id=1, name="10", farmId=1, areaInHa=2.5, field=f1, price=50000, showOnFarmlandsScreen=true}, [2]={id=2, name="2", farmId=0, areaInHa=1, field=f1, price=30000},
   [3]={id=3,name="3",farmId=2,field=f1} }, getPricePerHa=function() return 60000 end }

for i = 10, 21 do g_farmlandManager.farmlands[i] = { id = i, name = tostring(i), farmId = 0, field = f1 } end -- 12 more fields of other owners (> 6 per pass)
g_farmlandManager.farmlands[40] = { id = 40, name = "40", farmId = 0, areaInHa = 0.6 }  -- plantation: no Field object
g_farmlandManager.farmlands[43] = { id = 43, name = "43", farmId = 0, areaHa = 1 }    -- yard: a few stray plants in grass
g_farmlandManager.farmlands[44] = { id = 44, name = "44", farmId = 0, areaHa = 1 }    -- coffee rows (half) + grass between: painted whole by the game
g_farmlandManager.farmlands[42] = { id = 42, name = "42", farmId = 0, areaHa = 3 }    -- natural meadow: ignored
g_farmlandManager.farmlands[41] = { id = 41, name = "41", farmId = 0, areaInHa = 5 }    -- forest: no field, no crop
g_farmlandManager.getFarmlandIdAtWorldPosition = function(self, x, z)
  if x >= 700 and x <= 800 and z >= 700 and z <= 760 then return 40 end
  if x >= -300 and x <= -200 and z >= -300 and z <= -200 then return 41 end
  if x >= 300 and x <= 400 and z >= 300 and z <= 360 then return 42 end
  if x >= 600 and x <= 700 and z >= 500 and z <= 560 then return 43 end
  if x >= 500 and x <= 596 and z >= 500 and z <= 560 then return 44 end
  return 0
end
g_gui = { open = true, getIsGuiVisible = function(s) return s.open end }
dofile(MODPATH)
function frame(dt) for _,l in ipairs(listeners) do if l.update then l:update(dt) end end end
-- n x dt ms of play, in frames of 100 ms (one section at most runs per frame)
function runUpdates(n, dt) for i=1,n*dt/100 do frame(100) end end
-- helpers of the audit tests
function addOwnedFields(from, to)
  for i = from, to do g_farmlandManager.farmlands[i] = { id = i, name = tostring(i), farmId = 1, areaInHa = 1, field = { areaHa = 1,
    getCenterOfFieldWorldPosition = f1.getCenterOfFieldWorldPosition, densityMapPolygon = f1.densityMapPolygon } } end
end
function fieldPasses() -- passes of the fields section until it returns data: number of passes, ids, most fields read in one pass
  local most = 0
  for i = 1, 60 do
    local before = Almanach.fieldScan and #Almanach.fieldScan.queue or 0
    local d = Almanach:collectFields()
    if i > 1 then most = math.max(most, before - #Almanach.fieldScan.queue) end
    if d ~= nil then local ids = {}; for _, e in ipairs(d) do ids[#ids + 1] = e.id end; return i, table.concat(ids, ","), most end
  end
end
realOpen = io.open
function failOpen(pattern) io.open = function(p, m) if p:find(pattern) then return nil end return realOpen(p, m) end end
function sectionOf(name) for _, s in ipairs(Almanach.sections) do if s.name == name then return s end end end
for _,l in ipairs(listeners) do if l.loadMap then l:loadMap("x") end end
function stop() for _,l in ipairs(listeners) do if l.deleteMap then l:deleteMap() end end end
function start() for _,l in ipairs(listeners) do if l.loadMap then l:loadMap("x") end end end
function bookings()
  Farm.changeBalance(theFarm, 5000, MoneyType.HARVEST)
  Farm.changeBalance(theFarm, -300, MoneyType.FUEL)
  Farm.changeBalance(theFarm, 0, MoneyType.FUEL)
end
function money() return theFarm.money end
'''
lua.globals().MODPATH = MOD
lua.execute(mock)
# prefill during loading: phase "loaded" (loadMission00Finished) only reads the PF share, phase "start" (onStartMission) writes every regular section
lua.execute("g_gui.open = false; Mission00.loadMission00Finished()")
_dd = out + "/modSettings/FS25_Almanach/"
PHASE1_FILES = sorted(os.listdir(_dd)) if os.path.isdir(_dd) else []
PHASE1_SAMPLED = lua.eval("Almanach.pfSampled[1]")
lua.execute("Mission00.onStartMission(); g_gui.open = true")
def _rd(n):
    try: return json.load(open(_dd + n + ".json"))
    except Exception as e: return None
PRE = {n: _rd(n) for n in ("farm", "fields", "vehicles", "storage", "productions", "status", "catalog", "probe", "otherfields", "plantations")}
lua.globals().bookings()
lua.globals().runUpdates(30, 3000)   # enough for every section incl. one-shots (probe at 20 s)
lua.globals().stop()
# PF analysed share is only read while a menu is open (115 ms per farmland in game): closed menu -> no read
lua.execute("Almanach.pfSampled = {}; Almanach.pfSampledT = {}; Almanach.pfIdleT = 0; g_gui.open = false; Almanach:collectPfSampled()")
PF_NO_READ_CLOSED = lua.eval("next(Almanach.pfSampled) == nil")

d = out + "/modSettings/FS25_Almanach/"
files = sorted(os.listdir(d)) if os.path.isdir(d) else []
print("files:", files)
ok = True
J = {}
for f in files:
    raw = open(d + f, encoding="utf-8").read()
    try:
        J[f[:-5]] = json.loads(raw)
    except Exception as e:
        ok = False; print("INVALID", f, e, raw[:200]); continue
    print("OK", f, len(raw), "bytes")

expected = ["farm", "finances", "vehicles", "storage", "productions", "husbandries", "fields", "market",
            "contracts", "farmlands", "bank", "fieldshapes", "otherfields", "placeables", "rules", "catalog", "probe", "status"]
missing = [e for e in expected if e not in J]
print("missing sections:", missing)
ok = ok and not missing

def check(label, cond):
    global ok
    print(("  ok   " if cond else "  FAIL ") + label)
    ok = ok and bool(cond)

if not missing:
    f = J["farm"]["data"]
    check("farm: money after 4700 net bookings", f["money"] == 123456.5 + 4700)
    check("farm: weather current + forecast", f["weather"]["type"] == "SUN" and len(f["weather"]["hourly"]) == 24 and len(f["weather"]["daily"]) == 7)
    check("farm: settings", f["settings"].get("economicDifficulty") == 2)
    mp = f.get("map") or {}
    check("farm: map info (terrain size, zip of the map mod, image path read from the map xml)", mp.get("terrainSize") == 2048 and mp.get("modFile") == "C:/Users/me/mods/FS25_Deutschland.zip" and mp.get("imagePath") == "C:/Users/me/mods/FS25_Deutschland.zip/maps/overview.png" and mp.get("imageFilename") == "maps/overview.png" and mp.get("gameDir") == "C:/Games/FS25/" and mp.get("width") == 2048)
    # plantations: grid scan of the farmlands that have no Field object
    lua.execute("Almanach.plant = nil; Almanach.pfForceAll = true")
    lua.execute("for i = 1, 80 do local d = Almanach:collectPlantations(); if d ~= nil then PLANT_D = d end if PLANT_D ~= nil and PLANT_D.scanned then break end end Almanach.pfForceAll = false")
    plc = lua.eval("PLANT_D ~= nil and #PLANT_D.plantations or -1")
    check("plantations: parcels found (40 and 44; forest, meadow and the yard left out)", plc == 2)
    ncells = lua.eval("#PLANT_D.plantations[1].cells // 2")
    pf_id = lua.eval("PLANT_D.plantations[1].farmlandId")
    pf_fruit = lua.eval("PLANT_D.plantations[1].fruit")
    pf_gs = lua.eval("PLANT_D.plantations[1].gs")
    # the area is 100 x 60 m = about 7 x 4 cells of 16 m (centres 8 mod 16 inside it): all of them hit through an offset point
    check("plantations: cells of the 100x60 m block found despite the empty cell centres", 20 <= ncells <= 40)
    p44 = lua.eval("(function() for _, e in ipairs(PLANT_D.plantations) do if e.farmlandId == 44 then return #e.cells // 2 end end return -1 end)()")
    check("plantations: parcel dominated by the crop is exported WHOLE (coffee half + grass half), got %s cells" % p44, 20 <= p44 <= 30)
    check("plantations: stray plants in a yard (under 25 % of the parcel) are not exported", lua.eval("(function() for _, e in ipairs(PLANT_D.plantations) do if e.farmlandId == 43 then return true end end return false end)()") is False)
    check("plantations: farmland id, dominant crop, growth", pf_id == 40 and pf_fruit == 28 and pf_gs == 5)
    check("plantations: meadow parcel ignored, but counted in `seen`", lua.eval("(function() for _, e in ipairs(PLANT_D.seen) do if e.id == 42 then return e.cells > 5 end end return false end)()") is True)
    check("plantations: scan flagged as finished", lua.eval("PLANT_D.scanned") is True)
    check("farm: counts", f["counts"]["fieldsOwned"] == 1 and f["counts"]["areaHa"] == 2.5)
    fin = J["finances"]["data"]
    check("finances: income/expense observed", fin["session"]["income"] == 5000 and fin["session"]["expense"] == 300)
    check("finances: by type", fin["session"]["byType"]["harvestIncome"]["income"] == 5000)
    check("finances: engine stats dumped", fin["stats"]["statistics"]["workedHectares"]["total"] == 12.5)
    v = J["vehicles"]["data"]
    check("vehicles: 3 owned (no pallet / foreign)", len(v) == 3)
    t = [x for x in v if x["id"] == "veh1"][0]
    check("vehicles: hours = ms / 3.6e6", t["hours"] == 2)
    check("vehicles: damage/wear/dirt from vehicle methods", t["damage"] == 12.3 and t["wear"] == 50 and t["dirt"] == 25)
    check("vehicles: fuels split diesel/def", {x["type"] for x in t["fuels"]} == {"DIESEL", "DEF"})
    check("vehicles: loads", any(x["fillType"] == "WHEAT" for x in t["loads"]))
    check("vehicles: values", t["sellValue"] == 60000 and t["repairCost"] == 1200 and t["dailyUpkeep"] == 35.5)
    check("vehicles: motor block", t["motor"]["rpm"] == 1800 and t["motor"]["loadPct"] == 60)
    check("vehicles: attached implement", t["attached"] == ["veh2"] and [x for x in v if x["id"] == "veh2"][0]["rootId"] == "veh1")
    a1 = t.get("ads")
    check("ads 0.9: condition/status/excluded", a1 and a1["condition"] == 62 and a1["status"] == "ready" and a1["excluded"] is False)
    check("ads 0.9: only discovered breakdowns", a1 and [b["id"] for b in a1["breakdowns"]] == ["engine_overheat"] and a1["breakdowns"][0]["stage"] == 2)
    a3 = [x for x in v if x["id"] == "veh3"][0].get("ads")
    check("ads 0.12: excluded + progress shape", a3 and a3["excluded"] is True and a3["status"] == "broken" and a3["breakdowns"][0]["progress"] == 0.46)
    check("ads: absent on vehicles without the specialization", "ads" not in [x for x in v if x["id"] == "veh2"][0])
    check("rules: ads present + version", J["rules"]["data"].get("ads") == {"present": True, "version": "0.12.2.2"})
    bk = J["bank"]["data"]
    check("bank: mod version + rules.bank", bk["version"] == "1.1.0.1" and J["rules"]["data"]["bank"] == {"present": True, "version": "1.1.0.1"})
    check("bank: only this farm's loans, ordered by id", [l["id"] for l in bk["loans"]] == [1, 2, 3])
    check("bank: the mod's own list keeps its order", lua.eval("BANK_LIST[1].id == 2 and BANK_LIST[2].id == 1 and BANK_LIST[3].id == 3"))
    check("bank: loan fields", bk["loans"][0]["type"] == 1 and bk["loans"][0]["restAmount"] == 150000.46 and bk["loans"][0]["monthlyPayment"] == 3660.5 and bk["loans"][1]["type"] == 3 and bk["loans"][2]["paidOff"] is True)
    check("bank: infinite DSCR is left out (absent = unknown)", "dscr" not in bk["loans"][2])
    check("bank: outstanding = non paid-off rest amounts", bk["outstanding"] == 190000.46)
    check("bank: rate + trend + history", bk["rate"]["base"] == 3.5 and bk["rate"]["trend"] == 2 and len(bk["rate"]["history"]) == 2)
    check("bank: rate table per risk and type", bk["rate"]["byRiskType"]["1-1"] == 3.5 and bk["rate"]["byRiskType"]["2-2"] == 5.0 and bk["rate"]["byRiskType"]["4-3"] == 13.5)
    check("bank: settings", bk["settings"]["leverageRatio"] == 6 and bk["settings"]["dynamicRate"] is True and bk["settings"]["earlyRepaymentPenalty"] == 1.5)
    check("bank: ledger + capacity", bk["bank"]["equity"] == 500000 and bk["bank"]["availableCapacity"] == 2000000 and bk["bank"]["concentrationLimit"] == 750000 and bk["bank"]["portfolioByRisk"] == [100000, 200000, 90000, 0])
    check("bank: credit standing", bk["avgIncome"] == 52000 and bk["assets"] == 800000 and bk["borrowerLimit"] == 600000 and bk["effectiveLimit"] == 450000)
    check("bank: annual report", bk["years"] == [{"year": 1, "interestPaid": 900, "principalPaid": 8000, "loansOpened": 2, "loansClosed": 1}])
    s = J["storage"]["data"]
    kinds = sorted(x["kind"] for x in s["silos"])
    check("storage: kinds", kinds == ["bunkerSilo", "manureHeap", "objectStorage", "silo", "siloExtension"])
    check("storage: pallets + bales grouped", s["pallets"][0]["count"] == 1 and s["bales"][0]["level"] == 4000)
    check("storage: extension per-type capacity summed", [x for x in s["silos"] if x["kind"] == "siloExtension"][0]["capacity"] == 2000)
    p = J["productions"]["data"][0]
    check("productions: chain status + cycles", p["chains"][0]["status"] == "running" and p["chains"][0]["cyclesPerMonth"] == 60)
    ch = {c["id"]: c for c in p["chains"]}
    check("productions: engine reason + enabled flag per chain", [ch[k]["status"] for k in "abcd"] == ["running", "missing_inputs", "no_output_space", "inactive"] and [ch[k]["enabled"] for k in "abcd"] == [True, True, True, False] and [ch[k]["active"] for k in "abcd"] == [True, False, False, False])
    check("rules: engine PROD_STATUS values exported", J["rules"]["data"]["productionStatus"] == {"INACTIVE": 0, "RUNNING": 1, "MISSING_INPUTS": 2, "NO_OUTPUT_SPACE": 3})
    check("productions: output mode sell", p["outputs"][0]["mode"] == "sell")
    h = J["husbandries"]["data"][0]
    check("husbandries: type + clusters", h["animalType"] == "COW" and len(h["clusters"]) == 2 and h["clusters"][0]["subType"] == "COW_HOLSTEIN")
    check("husbandries: health weighted by the animals (5 at 80, 3 at 60)", h["health"] == 72.5)
    check("husbandries: the translated health row is dropped, the others stay", [r["title"] for r in h["clusters"][0]["infos"]] == ["Âge"])
    check("husbandries: productivity + conditions + food", h["productivity"] == 72 and len(h["conditions"]) == 2 and h["food"][0]["title"].startswith("RTM"))
    check("husbandries: cluster raw fields (no tables)", h["clusters"][0]["fields"].get("reproduction") == 0.4 and "visual" not in h["clusters"][0]["fields"])
    fl = J["fields"]["data"]
    check("fields: 1 owned field, crop + soil", len(fl) == 1 and fl[0]["crop"] == "WHEAT" and fl[0]["soil"]["lime"] == 3 and fl[0]["harvestReady"] is True)
    check("fields: sampled several points", fl[0]["samples"] > 5)
    check("prefill: sections written before the first update (menu closed)", all(PRE[n] is not None for n in ("farm", "fields", "vehicles", "storage", "productions", "status")))
    check("prefill(start): ALL other fields read in one pass (not 6 per 4 s)", PRE["otherfields"] is not None and len(PRE["otherfields"]["data"]) == 14)
    check("prefill(loaded): reads PF share only, writes no file", PHASE1_SAMPLED == 0.75 and PHASE1_FILES == [])
    check("prefill: catalogue written at Start, probe left for later", PRE["catalog"] is not None and PRE["probe"] is None)
    check("prefill(start): plantation grid read to the end", PRE["plantations"] is not None and PRE["plantations"]["data"]["scanned"] is True)
    check("prefill: PF sampled read during loading", PRE["fields"] is not None and PRE["fields"]["data"][0]["pf"].get("sampled") == 0.75)
    check("pfsampled: no read while no menu is open", PF_NO_READ_CLOSED is True)
    check("fields: PF farmland counters (period + total), non numeric ignored", fl[0].get("pfStats") == {"period": {"usedFuel": 96.46, "yield": 31200, "usedSeeds": 330}, "total": {"usedFuel": 455, "yield": 148600, "subsidies": 2400}})
    check("fields: PF nitrogen/pH/soil per field + yield / seeding rate", fl[0]["pf"] == {"nitrogen": 100.0, "ph": 6.4, "soilType": 2, "soilCounts": [0, fl[0]["samples"], 0, 0], "sampled": 0.75, "yield": 67.5, "yieldShare": 1, "seedRate": 2})
    ru = J["rules"]["data"]
    check("rules: engine limits", ru["limits"]["SPRAY_LEVEL"] == 3 and ru["limits"]["LIME_LEVEL"] == 2 and ru["limits"]["STONE_LEVEL"] == 3)
    check("rules: PF found via mod env", ru["pf"]["found"] is True and ru["pf"]["source"] == "_G.FS25_precisionFarming.g_precisionFarming")
    check("rules: PF api that answered", ru["pf"]["api"] == {"nitrogen": "getLevelAtWorldPos", "ph": "getPhValueAtWorldPos", "soil": "getTypeIndexAtWorldPos"})
    check("rules: units mod detected", ru["units"]["litersToTonnes"] is True and ru["units"]["pricePerTonne"] is True and ru["units"]["imperial"] is False)
    check("rules: PF map ranges", ru["pf"]["maps"]["pHMap"]["min"] == 5 and ru["pf"]["maps"]["nitrogenMap"]["max"] == 220)
    check("probe: PF objects described", "pf.nitrogenMap" in J["probe"]["data"] and "fieldGroundSystem" in J["probe"]["data"])
    pr = J["productions"]["data"][0]
    check("productions: sharedThroughput default true + enabledChains", pr["sharedThroughput"] is True and pr["enabledChains"] == 1)
    # engine flow x 24 x timeAdjustment (mock env has no timeAdjustment -> 1 / daysPerPeriod = 1/3)
    check("husbandries: food/water per day from engine flow", h["foodPerDay"] == 800 and h["foodPerHour"] == 100 and h["waterPerDay"] == 320 and h["waterPerHour"] == 40)
    check("husbandries: straw eaten, manure and slurry made per day", h["strawPerDay"] == 80 and h["manurePerDay"] == 48 and h["slurryPerDay"] == 120 and h["slurryPerHour"] == 15)
    fr_ = h.get("foodRules") or {}
    check("husbandries: food rules (consumption type + eat weights)", fr_.get("consumptionType") == "PARALLEL" and [g["eatWeight"] for g in fr_.get("groups", [])] == [0.5, 0.25])
    check("husbandries: position + meadow flag", "hasMeadow" in J["husbandries"]["data"][0] and J["husbandries"]["data"][0]["hasMeadow"] is False)
    check("fields: weed state histogram (counts per state, not a mean)", len(fl[0]["weedStates"]) == 16 and fl[0]["weedStates"][4] == fl[0]["samples"] and sum(fl[0]["weedStates"]) == fl[0]["samples"])
    check("fields: crop plantsWeed flag exported", fl[0]["plantsWeed"] is False)
    check("fields: ground type name", fl[0]["groundType"] == "PLOWED")
    m = J["market"]["data"]
    check("market: station + price + trend", m["stations"][0]["fillTypes"][0]["price"] == 0.5234 and m["stations"][0]["fillTypes"][0]["trend"] == "CLIMBING")
    gd = m["greatDemands"]
    check("market: great demands exported raw (station, product, multiplier, duration, running; strings dropped)", len(gd) == 1 and gd[0]["station"] == "Moulin" and gd[0]["fillTypeIndex"] == 3 and gd[0]["demandMultiplier"] == 1.4 and gd[0]["demandDuration"] == 12 and gd[0]["isRunning"] is True and "label" not in gd[0] and m["greatDemandsListFound"] is True)
    check("market: seasonal factors", m["fillTypes"][0]["seasonFactors"][4] == 1.2 and m["priceMultiplier"] == 1.5)
    c = J["contracts"]["data"]
    check("contracts", len(c) == 5 and c[0]["mine"] and c[0]["completion"] == 35 and c[0]["field"] == 1)
    check("contracts: field contract never started is not touched (completion 0, engine state left uninitialised)",
          c[1]["completion"] == 0 and lua.eval("missionNotStarted.engineErrors") == 0 and lua.eval("missionNotStarted.isFieldCompletionInitialized") is None)
    check("contracts: started field contract reports its completion", c[2]["completion"] == 50 and c[3]["completion"] == 50)
    check("contracts: client that joined late reads the completion sent by the server", c[4]["completion"] == 42)
    check("contracts: getCompletion() is never called", lua.eval("missionNotStarted.getterCalls + missionStarted.getterCalls + missionRunning.getterCalls + missionLateClient.getterCalls") == 0)
    sh = J["fieldshapes"]["data"]
    check("fieldshapes: all fields with outline + map id", len(sh["fields"]) == 15 and sh["mapId"] == "FS25_Deutschland" and sh["fields"][0]["poly"] == [0, 0, 200, 0, 200, 400, 0, 400])
    of = J["otherfields"]["data"]
    check("otherfields: only the fields the player does not own", [x["farmlandId"] for x in of] == [2, 3] + list(range(10, 22)) and of[0]["crop"] and of[0]["groundType"] == "PLOWED")
    check("otherfields: soil levels + weed states like owned fields", of[0]["soil"]["plow"] == 1 and of[0]["soil"]["lime"] == 3 and len(of[0]["weedStates"]) == 16 and sum(of[0]["weedStates"]) == of[0]["samples"])
    check("rules: ground type names", [g["name"] for g in J["rules"]["data"]["groundTypes"]] == ["NONE", "STUBBLE_TILLAGE", "PLOWED"])
    fm = J["farmlands"]["data"]
    check("farmlands: owned + for sale", len(fm["farmlands"]) == 20 and [x for x in fm["farmlands"] if x["id"] == 2][0]["forSale"])
    pl = J["placeables"]["data"]
    check("placeables: totals", pl["totalDailyUpkeep"] == 70 and len(pl["placeables"]) == 7)
    cat = J["catalog"]["data"]
    check("catalog", any(x["name"] == "WHEAT" for x in cat["fillTypes"]) and cat["fruitTypes"][0]["name"] == "WHEAT")
    mass = {x["name"]: x.get("massPerLiter") for x in cat["fillTypes"]}
    check("catalog: mass per litre keeps its digits", mass["SUNFLOWER"] == 0.00035 and mass["CANOLA"] == 0.0006123 and mass["WHEAT"] == 0.0008)
    check("json: values from 1 up keep 4 decimals, tiny ones are not 0", lua.eval("Almanach.toJSON(1234567.891)") == "1234567.8910" and json.loads(lua.eval("Almanach.toJSON(-0.00004)")) == -0.00004)
    check("catalog: crop map colour from the engine", cat["fruitTypes"][0]["mapColor"] == [0.6172, 0.4072, 0.0782])
    pr = J["probe"]["data"]
    check("probe: describes engine objects", "farm" in pr and "environment" in pr and "husbandry.cluster" in pr and "field.fieldState" in pr)
    st = J["status"]
    check("status: running, no section errors", st["running"] is False or st["errors"] == {})
    check("contracts: actual costs + spawned flag", "actualVehicleCosts" in c[0] and c[0]["spawnedVehicles"] is False)
    check("vehicles: property name", "propertyName" in t and t["missionVehicle"] is False)

# second mission in the same game process (another savegame loaded without quitting the game): the previous mission's state must be gone
# and every file must carry the new session id so the app can tell them apart.
if not missing:
    s1 = lua.eval("Almanach.session")
    check("session: the id is written in every section and in status.json", bool(s1) and all(J[n].get("session") == s1 for n in ("farm", "finances", "catalog", "fieldshapes", "status")))
    check("session: state of the first mission is filled (else the reset below proves nothing)", lua.eval("Almanach.shapesDone == true and Almanach.moneyHits > 0 and next(Almanach.fin) ~= nil and Almanach.plant ~= nil"))
    st_end = json.load(open(d + "status.json"))
    check("deleteMap: last status says not running, with the session", st_end.get("running") is False and st_end.get("session") == s1)
    check("deleteMap: the dead instance writes nothing any more", lua.eval("Almanach.dir == nil"))
    lua.globals().runUpdates(10, 3000)
    check("deleteMap: updates after the end of the mission are inert", json.load(open(d + "status.json")).get("running") is False)
    lua.execute("g_farmManager:getFarmById(1).money = 200000; g_gui.open = false")
    lua.globals().start()
    check("second mission: new session id", lua.eval("Almanach.session") not in (None, s1))
    check("second mission: session totals, one-shot flags, PF and field caches reset",
          lua.eval("Almanach.moneyHits == 0 and next(Almanach.fin) == nil and Almanach.shapesDone == nil and Almanach.plant == nil and Almanach.pf == nil and next(Almanach.pfSampled) == nil and #Almanach.otherQueue == 0 and Almanach.prefilled == nil"))
    check("second mission: one-shot sections armed again", lua.eval("(function() for _, s in ipairs(Almanach.sections) do if s.done or s.runs then return false end end return true end)()"))
    lua.execute("Mission00.loadMission00Finished(); Mission00.onStartMission(); g_gui.open = true")
    lua.globals().runUpdates(30, 3000)
    s2 = lua.eval("Almanach.session")
    J2 = {n: json.load(open(d + n + ".json")) for n in ("farm", "finances", "catalog", "fieldshapes", "status")}
    check("second mission: every file rewritten under the new session (catalog and field outlines included)", all(J2[n].get("session") == s2 for n in J2))
    check("second mission: money is the new savegame's, session income starts from zero", J2["farm"]["data"]["money"] == 200000 and J2["finances"]["data"]["session"]["income"] == 0)

# fixes of the 21 Dec audit
if not missing:
    print("audit fixes")
    live = lambda n: json.load(open(d + n + ".json"))
    check("engine methods: no error reported in a healthy game (PF name search included)", lua.eval("next(Almanach.methodErrors) == nil") and live("status").get("methodErrors") == {})

    # 1. one section per frame
    lua.execute("""
      COUNT, MOST, NAMES = 0, 0, {}
      local orig = Almanach.runSection
      Almanach.runSection = function(s) COUNT = COUNT + 1; NAMES[s.name] = true; return orig(s) end
      for _, s in ipairs(Almanach.sections) do s.timer = s.every end
      for i = 1, 40 do COUNT = 0; frame(16); MOST = math.max(MOST, COUNT) end
      Almanach.runSection = orig
      NRUN, NLIVE = 0, 0
      for _ in pairs(NAMES) do NRUN = NRUN + 1 end
      for _, s in ipairs(Almanach.sections) do if not s.done then NLIVE = NLIVE + 1 end end""")
    check("update: every section due at once -> one per frame, none forgotten", lua.eval("MOST") == 1 and lua.eval("NRUN >= NLIVE and NLIVE > 10"))

    # 3. fields read a few at a time
    lua.execute("addOwnedFields(50, 60); Almanach.fieldScan = nil")
    n, ids, most = lua.globals().fieldPasses()
    check("fields: 12 fields read over several passes (%s), at most 4 per pass, file only when complete" % n, n == 3 and most == 4 and ids == "10," + ",".join(str(i) for i in range(50, 61)))
    check("fields: nothing read again before the next cycle", lua.eval("Almanach:collectFields() == nil and #Almanach.fieldScan.queue == 0"))
    lua.execute("addOwnedFields(61, 61); g_farmlandManager.farmlands[50].farmId = 0")
    n, ids, most = lua.globals().fieldPasses()
    check("fields: a field just bought is exported at once, a sold one leaves", n == 1 and ids == "10," + ",".join(str(i) for i in range(51, 62)))
    lua.execute("Almanach.fieldScan = nil; CLOCK_STEP = 0.005")
    n, ids, most = lua.globals().fieldPasses()
    check("fields: a slow read stops the pass after one field", most == 1 and n == 12)
    lua.execute("CLOCK_STEP = 0.00002; Almanach.fieldScan = nil; BROKEN = g_farmlandManager.farmlands[55].field; g_farmlandManager.farmlands[55].field = { areaHa = 1, getCenterOfFieldWorldPosition = f1.getCenterOfFieldWorldPosition, densityMapPolygon = { pointsX = {1, 2, 3}, pointsZ = {} } }")
    n, ids, most = lua.globals().fieldPasses()
    check("fields: one unreadable field does not hide the others, and is reported", "55" not in ids.split(",") and "56" in ids.split(",") and lua.eval("Almanach.failed['fields:read'] ~= nil"))
    lua.execute("g_farmlandManager.farmlands[55].field = BROKEN; Almanach.fieldScan.passes = 100")
    n, ids, most = lua.globals().fieldPasses()
    check("fields: the error is cleared once the field reads again", "55" in ids.split(",") and lua.eval("Almanach.failed['fields:read'] == nil"))
    lua.execute("for i = 50, 61 do g_farmlandManager.farmlands[i] = nil end")

    # 4. crop planted on grass, found by the 10 min rescan
    lua.execute("""
      function scanAll() Almanach.pfForceAll = true; for i = 1, 80 do local r = Almanach:collectPlantations(); if r ~= nil then PLANT_D = r end end Almanach.pfForceAll = false end
      function parcel(id) for _, e in ipairs(PLANT_D.plantations) do if e.farmlandId == id then return e end end end
      Almanach.plant = nil; scanAll(); BEFORE = parcel(42)
      MEADOW_PLANTED = true; Almanach.plant.rescanAt = 0; Almanach.plant.lastWrite = -1000; scanAll()
      Almanach.plant.lastWrite = -1000; Almanach.plant.dirty = true; scanAll()
      local e, pos = parcel(42), {}
      DUP = false
      if e then for i = 1, #e.cells, 2 do local k = e.cells[i] .. "/" .. e.cells[i + 1]; DUP = DUP or pos[k] ~= nil; pos[k] = true end end""")
    check("plantations: coffee planted on a meadow is found by the rescan", lua.eval("BEFORE == nil and parcel(42) ~= nil and parcel(42).fruit == 28 and #parcel(42).cells >= 40"))
    check("plantations: its cells are listed once, the seen counts follow", lua.eval("DUP == false and Almanach.plant.seen[42].fruit[26] == 0 and #Almanach.plant.idle[42] == 0"))

    # 5. time budget checked at every cell, silent passes timed
    lua.execute("Almanach.plant = nil; CLOCK_STEP = 0.0015; Almanach.timing = {}; Almanach.runSection(sectionOf('plantations')); CLOCK_STEP = 0.00002")
    check("plantations: the pass stops as soon as 4 ms are spent", lua.eval("Almanach.plant.idx") <= 3)
    check("plantations: a pass that writes nothing is timed", lua.eval("Almanach.timing.plantations.runs") == 1)
    lua.execute("MEADOW_PLANTED = nil; Almanach.plant = nil")

    # 10. a getter that throws: value left out, logged once, listed in status.json
    lua.execute("""
      LOG = {}; realPrint = print; print = function(s) LOG[#LOG + 1] = tostring(s) end
      local function boom() error("engine boom") end
      veh1 = g_currentMission.vehicleSystem.vehicles[1]
      KEEP = { veh1.getDamageAmount }
      veh1.getDamageAmount = boom
      for _, p in ipairs(g_currentMission.placeableSystem.placeables) do
        if p.spec_husbandry then HUSB = p; KEEP[2], KEEP[3] = p.getHusbandryFillLevel, p.getTotalFood; p.getHusbandryFillLevel = boom; p.getTotalFood = boom end
        if p.spec_productionPoint then PP = p.spec_productionPoint.productionPoint; KEEP[4] = PP.getFillLevel; PP.getFillLevel = boom end
      end
      runUpdates(12, 3000)
      print = realPrint
      NLOG = 0
      for _, l in ipairs(LOG) do if l:find("getDamageAmount", 1, true) then NLOG = NLOG + 1 end end""")
    v1 = [x for x in live("vehicles")["data"] if x["id"] == "veh1"][0]
    h1, p1, st1 = live("husbandries")["data"][0], live("productions")["data"][0], live("status")
    check("broken getter: damage left out, wear still there", "damage" not in v1 and v1["wear"] == 50)
    check("broken getter: no empty tank, no empty trough", "water" not in h1 and h1["outputs"] == [] and "foodTotal" not in h1 and "foodCapacity" not in h1 and p1["inputs"] == [] and p1["outputs"] == [])
    check("broken getter: logged once, listed in status.json", lua.eval("NLOG") == 1 and {"getDamageAmount", "getHusbandryFillLevel", "getTotalFood", "getFillLevel"} <= set(st1["methodErrors"]) and "vehicles" not in st1["errors"])
    lua.execute("veh1.getDamageAmount = KEEP[1]; HUSB.getHusbandryFillLevel = KEEP[2]; HUSB.getTotalFood = KEEP[3]; PP.getFillLevel = KEEP[4]")
    lua.execute("local fs = FieldState.new(); FieldState.new = (function(old) return function() local s = old(); s.stoneLevel = nil; return s end end)(FieldState.new); Almanach.fieldScan = nil; SOIL = nil; for i = 1, 5 do local r = Almanach:collectFields(); if r then SOIL = r[1].soil; break end end")
    check("fields: a soil level the engine does not give is left out", lua.eval("SOIL.stone == nil and SOIL.lime == 3"))

    # 11 + low severity: failed writes, new mission
    lua.globals().stop()
    lua.execute("VehiclePropertyState = { OWNED=2, LEASED=1, MISSION=3 }; g_gui.open = false; PF_API = Almanach.pfApi")
    lua.globals().start()
    check("second mission: PF method names searched again", lua.eval("PF_API ~= nil and Almanach.pfApi == nil"))
    lua.execute("failOpen('%.json$')")  # every file refused
    lua.execute("Mission00.loadMission00Finished(); Mission00.onStartMission(); runUpdates(12, 3000)")
    check("write refused: one-shot sections are not marked as done", lua.eval("Almanach.shapesDone == nil and not sectionOf('catalog').done and Almanach.failed['io:catalog'] ~= nil"))
    lua.execute("io.open = realOpen; runUpdates(25, 3000)")  # the slowest sections come back every 60 s
    left = set(live("status")["errors"])
    check("write possible again: only the plantations still wait for their 8 s (the mock clock hardly moves), got %s" % left, left <= {"io:plantations"} and lua.eval("Almanach.plant.dirty") is True)
    lua.execute("Almanach.plant.lastWrite = -1000; runUpdates(4, 3000)")
    s3 = lua.eval("Almanach.session")
    check("write possible again: catalog and outlines written, errors cleared", live("catalog")["session"] == s3 and live("fieldshapes")["session"] == s3 and lua.eval("Almanach.shapesDone == true and sectionOf('catalog').done == true") and live("status")["errors"] == {})
    check("second mission: enum names read again", [x for x in live("vehicles")["data"] if x["id"] == "veh1"][0]["propertyName"] == "LEASED")
    before = open(d + "farm.json").read()
    ok_calls = lua.eval("""(function()
      local g, j = Almanach.gameTime, Almanach.toJSON
      Almanach.gameTime = function() error("header boom") end
      local a = pcall(Almanach.runSection, sectionOf("farm"))
      local e1 = Almanach.failed.farm ~= nil
      Almanach.gameTime = g
      Almanach.toJSON = function() error("encode boom") end
      local b = pcall(Almanach.runSection, sectionOf("farm"))
      local e2 = Almanach.failed["io:farm"] ~= nil
      Almanach.toJSON = j
      io.open = function() return { write = function() error("disk boom") end, close = function() end } end
      local c = pcall(Almanach.runSection, sectionOf("storage"))
      local e3 = Almanach.failed["io:storage"] ~= nil
      io.open = realOpen
      return a and b and c and e1 and e2 and e3
    end)()""")
    check("header / encoding / write that throws: reported, never thrown at the game", ok_calls is True)
    check("failed encoding: the previous file is left intact", open(d + "farm.json").read() == before)
    lua.execute("Almanach.runSection(sectionOf('farm')); Almanach.runSection(sectionOf('storage'))")
    check("a passing error does not stay displayed", lua.eval("next(Almanach.failed) == nil"))
    lua.execute("local s = sectionOf('bank'); Almanach.failed.bank = 'old'; g_modIsLoaded.FS25_BankCredit = false; Almanach.runSection(s)")
    check("an error is cleared by a section that has nothing to write any more", lua.eval("Almanach.failed.bank == nil"))

# error path: break sections; must log once per streak, keep other sections alive and report in status.json
lua.execute("g_currentMission.vehicleSystem = { vehicles = 5 }; g_currentMission.placeableSystem = 7")
lua.globals().runUpdates(40, 3000)
st = json.load(open(d + "status.json"))
print("status after breaking vehicles/placeables:", st)
check("error path: failures reported in status.json", "vehicles" in st.get("errors", {}))

print("ALL OK" if ok else "FAILURES")
sys.exit(0 if ok else 1)
