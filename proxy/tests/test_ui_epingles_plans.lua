-- Test hors jeu de src/ui_epingles_plans.lua : lua proxy/tests/test_ui_epingles_plans.lua
local dir = arg[0]:match("^(.*)[/\\]") or ".";
local f = assert(io.open(dir .. "/../src/ui_epingles_plans.lua", "rb"));
local BLOCK = f:read("a");
f:close();

local function NewGame(dmt)
	local g = { player = 0, pins = {}, reads = 0, broadcasts = 0, deletes = 0, fog = {}, owners = {} };
	local events = {};
	for _, name in ipairs({ "LoadGameViewStateDone", "GameCoreEventPublishComplete", "LocalPlayerChanged",
		"CityAddedToMap", "CityTransfered", "DistrictAddedToMap", "BuildingAddedToMap", "ImprovementAddedToMap" }) do
		local handlers = {};
		events[name] = {
			Add = function(h) handlers[#handlers + 1] = h; end,
			Fire = function(...) for _, h in ipairs(handlers) do h(...); end end,
		};
	end
	local methods = {
		GetHexX = function(p) return p.x; end, GetHexY = function(p) return p.y; end,
		GetID = function(p) return p.id; end, GetPlayerID = function(p) return p.owner; end,
		GetIconName = function(p) return p.icon; end,
	};
	local mt = { __index = methods };
	function g.Pin(x, icon, owner)
		local id = x + 100;
		g.pins[id] = setmetatable({ id = id, x = x, y = 4, icon = "ICON_" .. icon, owner = owner or 0 }, mt);
		return id;
	end
	local cfg = {
		GetMapPins = function()
			g.reads = g.reads + 1;
			local pins = {};
			for id, pin in pairs(g.pins) do pins[id] = pin; end
			return pins;
		end,
		GetMapPinID = function(_, id) return g.pins[id]; end,
		DeleteMapPin = function(_, id)
			assert(g.pins[id] and g.pins[id].owner == 0);
			g.deletes = g.deletes + 1;
			if not g.refuse then g.pins[id] = nil; end
		end,
	};
	local function Row(t, key, index, name, extra)
		local row = extra or {};
		row[key] = name;
		t[index], t[name] = row, row;
	end
	local info = { Buildings = {}, Districts = {}, Improvements = {} };
	Row(info.Districts, "DistrictType", 0, "DISTRICT_CITY_CENTER");
	Row(info.Districts, "DistrictType", 1, "DISTRICT_CAMPUS");
	Row(info.Districts, "DistrictType", 2, "DISTRICT_WONDER");
	Row(info.Buildings, "BuildingType", 3, "BUILDING_PYRAMIDS", { IsWonder = true });
	Row(info.Buildings, "BuildingType", 4, "BUILDING_LIBRARY", { IsWonder = false });
	Row(info.Improvements, "ImprovementType", 5, "IMPROVEMENT_FARM", { Icon = "ICON_IMPROVEMENT_FARM" });
	Row(info.Improvements, "ImprovementType", 6, "IMPROVEMENT_MINE");
	Row(info.Improvements, "ImprovementType", 7, "IMPROVEMENT_ROMAN_FORT", { Icon = "ICON_IMPROVEMENT_FORT" });
	local env = setmetatable({
		Events = events, GameInfo = info, Game = { GetLocalPlayer = function() return g.player; end },
		PlayerConfigurations = { [0] = cfg, [1] = { GetMapPins = function() error("autre joueur"); end } },
		PlayersVisibility = { [0] = { IsVisible = function(_, x) return not g.fog[x]; end } },
		Map = { GetPlot = function(x, y)
			assert(not g.fog[x]);
			return { GetOwner = function() return g.owners[x] or 0; end };
		end },
		Cities = { GetPlotPurchaseCity = function() return { GetID = function() return 12; end }; end },
		Network = { BroadcastPlayerInfo = function() g.broadcasts = g.broadcasts + 1; end },
		Modding = { IsModActive = function(id) return dmt and id == "4ecfcc62-5471-4435-b295-590df213e8d8"; end },
	}, { __index = _G });
	local loadBlock = assert(load(BLOCK, "=mappinmanager.lua", "t", env));
	loadBlock(); loadBlock();
	g.e, g.Flush, g.Ready = events, events.GameCoreEventPublishComplete.Fire, events.LoadGameViewStateDone.Fire;
	function g.District(x, player, y) events.DistrictAddedToMap.Fire(player or 0, 7, 12, x, y or 4, 1, 0); end
	function g.Counts(label, reads, deletes, broadcasts)
		local result = string.format("%s : GetMapPins=%d DeleteMapPin=%d BroadcastPlayerInfo=%d",
			label, g.reads, g.deletes, g.broadcasts);
		assert(g.reads == reads and g.deletes == deletes and g.broadcasts == broadcasts, result);
		print(result);
	end
	return g;
end

do
	local g = NewGame();
	g.Pin(1, "DISTRICT_CAMPUS");
	g.District(1); g.e.CityAddedToMap.Fire(0, 12, 1, 4); g.Ready(); g.Ready(); g.Flush();
	g.Counts("sauvegarde", 0, 0, 0);
	for i = 1, 25 do
		g.District(1, 1);
		g.e.CityAddedToMap.Fire(1, 12, 1, 4);
		g.e.BuildingAddedToMap.Fire(1, 4, 3, 1, 0);
		g.e.ImprovementAddedToMap.Fire(1, 4, 5, 1);
		g.Flush();
	end
	g.Counts("100 événements étrangers", 0, 0, 0);
	g.District(2); g.Flush();
	g.Counts("sans épingle", 1, 0, 0);
	g.reads = 0;
	g.District(1); g.Flush(); g.Flush();
	g.Counts("campus à 0, puis lot vide", 1, 1, 1);
end

do
	local g = NewGame();
	g.Ready();
	local icons = { "DISTRICT_CITY_CENTER", "DISTRICT_CAMPUS", "BUILDING_PYRAMIDS", "IMPROVEMENT_MINE",
		"MAP_PIN_DISTRICT", "DISTRICT_WONDER", "IMPROVEMENT_FARM", "IMPROVEMENT_FORT" };
	for x, icon in ipairs(icons) do g.Pin(x, icon); end
	g.e.CityAddedToMap.Fire(0, 12, 1, 4);
	g.e.DistrictAddedToMap.Fire(0, 8, 12, 1, 4, 0);
	g.e.BuildingAddedToMap.Fire(2, 4, 3, 0, 0);
	g.e.DistrictAddedToMap.Fire(0, 9, 12, 3, 4, 2, 0);
	g.District(4);
	g.e.DistrictAddedToMap.Fire(0, 10, 12, 5, 4, 1, 100);
	g.e.CityAddedToMap.Fire(0, 13, 6, 4);
	g.e.ImprovementAddedToMap.Fire(7, 4, 5, 0);
	g.e.ImprovementAddedToMap.Fire(8, 4, 7, 0);
	g.Flush();
	g.Counts("lot : fondation, merveille, file, achat, aménagements", 1, #icons, 1);
	assert(not next(g.pins));
end

do
	local g = NewGame();
	g.Ready();
	for x, icon in ipairs({ "MAP_PIN_NO", "MAP_PIN_STRENGTH", "MAP_PIN_CIRCLE", "BUILDING_LIBRARY", "DISTRICT_INCONNU" }) do
		g.Pin(x, icon); g.District(x);
	end
	g.Pin(6, "DISTRICT_CAMPUS"); g.e.ImprovementAddedToMap.Fire(6, 4, 5, 0);
	g.Pin(7, "IMPROVEMENT_MINE"); g.e.ImprovementAddedToMap.Fire(7, 4, 5, 0);
	g.Pin(8, "BUILDING_PYRAMIDS"); g.e.BuildingAddedToMap.Fire(8, 4, 4, 0);
	g.Pin(9, "DISTRICT_CAMPUS", 1); g.District(9);
	g.Pin(10, "IMPROVEMENT_FARM"); g.owners[10] = 1; g.District(10);
	g.Pin(11, "DISTRICT_CITY_CENTER"); g.District(11, 0, 5);
	g.Flush();
	g.Counts("symboles, autre aménagement, bâtiment, allié, autre propriétaire ou case", 1, 0, 0);
end

do
	local g = NewGame();
	g.Ready();
	local id = g.Pin(1, "DISTRICT_CITY_CENTER");
	g.Flush(); g.Flush(); -- ordre refusé, annulé ou sans réponse
	g.fog[1] = true; g.District(1); g.fog[1] = nil; g.Flush();
	g.District(1); g.player = 1; g.e.LocalPlayerChanged.Fire(1, 0); g.Flush(); g.player = 0;
	g.Counts("sans pose, brouillard, changement de joueur", 0, 0, 0);
	g.e.CityAddedToMap.Fire(0, 12, 1, 4); g.e.CityTransfered.Fire(0, 12, 1); g.Flush();
	assert(g.pins[id]);
	g.e.CityAddedToMap.Fire(0, 13, 1, 4); g.Flush();
	g.Counts("transfert puis fondation différée", 2, 1, 1);
end

do
	local g = NewGame(true);
	g.Ready(); g.Pin(1, "DISTRICT_CAMPUS"); g.District(1); g.Flush();
	g.Counts("Detailed Map Tacks", 0, 0, 0);
	g = NewGame();
	g.Ready();
	local id = g.Pin(1, "DISTRICT_CAMPUS");
	g.District(1); g.pins[id] = nil; g.Flush();
	g.Counts("déjà retirée", 1, 0, 0);
	g.Pin(1, "DISTRICT_CAMPUS"); g.refuse = true; g.District(1); g.Flush(); g.Flush();
	g.Counts("suppression refusée", 2, 1, 0);
end

-- Lua 5.4 : table neuve par lecture, sans le coût de création des objets natifs ni celui du réseau.
for _, n in ipairs({75, 300}) do
	local g = NewGame();
	g.Ready();
	for x = 1, n do g.Pin(x, "DISTRICT_CAMPUS"); end
	local id = g.Pin(n, "DISTRICT_CAMPUS");
	local pin = g.pins[id];
	local loops = 4000;
	local start = os.clock();
	for i = 1, loops do
		g.pins[id] = pin;
		g.District(n);
		g.Flush();
	end
	assert(g.reads == loops and g.broadcasts == loops and g.deletes == loops);
	print(string.format("%d épingles : %.3f ms/pose (%d poses)", n, 1000 * (os.clock() - start) / loops, loops));
end
