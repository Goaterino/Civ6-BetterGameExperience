-- Test hors jeu de src/ui_mph_pm.lua :
--   lua proxy/tests/test_mph_pm.lua [dossier de Multiplayer Helper]
-- Le vrai data/MP_helper.lua de MPH (annotations HavokScript retirées) suivi du bloc, dans un
-- environnement simulé : un joueur part avant le début d'un tour et revient après.
-- 1. Slot gardé humain (POL) : ses unités gardent leurs mouvements, le tour les remet à neuf, le
--    retour n'ajoute rien (2 PM, pas 4).
-- 2. Sans POL : MPH immobilise puis rend, comme avant (0 pendant l'absence, puis ajout).
-- 3. Retour d'un joueur dont le départ n'a pas été vu : pas d'erreur, rien de rendu.
-- 4. Fonction native absente : MPH comme avant.

local dir = arg[0]:match("^(.*)[/\\]") or ".";
local function ReadFile(path)
	local f = assert(io.open(path, "rb"));
	local s = f:read("a");
	f:close();
	return s;
end
local function StripTypes(text)
	for _, t in ipairs({ "table", "number", "string", "boolean", "object", "userdata", "ifunction", "function" }) do
		text = text:gsub("([%w_%)%]])%s*:%s*" .. t .. "%f[^%w_(]", "%1");
	end
	return text;
end
local failures = 0;
local function Check(cond, what)
	if cond then
		print("ok    " .. what);
	else
		failures = failures + 1;
		print("ECHEC " .. what);
	end
end

local MPH = arg[1] or [[C:\Program Files (x86)\Steam\steamapps\workshop\content\289070\3307282026]];
local okRead, helper = pcall(ReadFile, MPH .. [[\data\MP_helper.lua]]);
if not okRead then
	print("MP_helper.lua absent, test sauté : " .. MPH);
	os.exit(0);
end
local BLOCK = ReadFile(dir .. "/../src/ui_mph_pm.lua");
local TEXT = StripTypes(helper) .. "\r\n" .. BLOCK;

-- Un événement LuaEvents : Add, Remove, appel.
local function NewEvent()
	local ev = { handlers = {} };
	function ev.Add(f) table.insert(ev.handlers, f); end
	function ev.Remove(f)
		for i, g in ipairs(ev.handlers) do
			if g == f then
				table.remove(ev.handlers, i);
				return;
			end
		end
	end
	setmetatable(ev, { __call = function(_, ...) for _, f in ipairs(ev.handlers) do f(...); end end });
	return ev;
end

-- Une partie : deux joueurs de deux unités (2 PM au maximum).
local function NewGame(slotGarde)
	local env = setmetatable({}, { __index = _G });
	env.print = function() end;
	local units = {};
	for p = 0, 1 do
		units[p] = { { id = 65536, moves = 2, max = 2 }, { id = 131073, moves = 2, max = 2 } };
	end
	local function Unit(u)
		return { GetID = function() return u.id; end, GetMovesRemaining = function() return u.moves; end, _u = u };
	end
	env.Players = {};
	for p = 0, 1 do
		env.Players[p] = {
			GetUnits = function()
				return { Members = function()
					local i = 0;
					return function()
						i = i + 1;
						if units[p][i] then return i, Unit(units[p][i]); end
					end;
				end };
			end,
			IsAlive = function() return true; end,
			GetTeam = function() return p; end,
		};
	end
	env.UnitManager = { ChangeMovesRemaining = function(unit, d) unit._u.moves = math.max(0, unit._u.moves + d); end };
	local ev = function() return { Add = function() end, Remove = function() end }; end
	env.GameEvents = setmetatable({}, { __index = function(t, k) local e = ev(); rawset(t, k, e); return e; end });
	env.Events = setmetatable({}, { __index = function(t, k) local e = ev(); rawset(t, k, e); return e; end });
	env.LuaEvents = setmetatable({}, { __index = function(t, k) local e = NewEvent(); rawset(t, k, e); return e; end });
	env.ExposedMembers = {};
	env.PlayerManager = { GetWasEverAliveMajorsCount = function() return 2; end, GetAliveMajorsCount = function() return 2; end };
	env.Game = { GetRandNum = function() return 0; end, GetCurrentGameTurn = function() return 1; end, SetProperty = function() end };
	env.GameConfiguration = { GetStartTurn = function() return 1; end };
	if slotGarde ~= nil then
		env.Civ6RolloverProxy_SlotGarde = function() return slotGarde and 1 or 0; end;
	end
	local chunk, err = load(TEXT, "@MP_helper.lua+ui_mph_pm.lua", "t", env);
	assert(chunk, err);
	chunk();
	local game = { env = env, units = units };
	-- Ce que fait DropControl.lua : départ, retour.
	function game.Drop(p) env.LuaEvents.UICPLPlayerDrop(p); end
	function game.Connect(p) env.LuaEvents.UICPLPlayerConnect(p); end
	-- Début de tour du jeu : mouvements remis à neuf.
	function game.NewTurn()
		for p = 0, 1 do
			for _, u in ipairs(units[p]) do u.moves = u.max; end
		end
	end
	function game.Moves(p) return units[p][1].moves, units[p][2].moves; end
	return game;
end

Check(load(TEXT) ~= nil, "MP_helper.lua suivi du bloc compile");

-- 1. POL : rien n'est retenu, rien n'est ajouté.
do
	local g = NewGame(true);
	Check(#g.env.LuaEvents.UICPLPlayerDrop.handlers == 1 and #g.env.LuaEvents.UICPLPlayerConnect.handlers == 1,
		"POL : un seul gestionnaire de départ et de retour");
	g.Drop(1);
	local a, b = g.Moves(1);
	Check(a == 2 and b == 2, "POL : départ, mouvements laissés (" .. a .. ", " .. b .. ")");
	g.NewTurn();
	g.Connect(1);
	a, b = g.Moves(1);
	Check(a == 2 and b == 2, "POL : départ avant le tour, retour après : 2 PM, pas 4 (" .. a .. ", " .. b .. ")");
	local a0 = g.Moves(0);
	Check(a0 == 2, "POL : l'autre joueur n'est pas touché");
end

-- 2. Sans POL : MPH comme avant.
do
	local g = NewGame(false);
	g.Drop(1);
	local a, b = g.Moves(1);
	Check(a == 0 and b == 0, "sans POL : départ, unités immobilisées");
	g.Connect(1);
	a, b = g.Moves(1);
	Check(a == 2 and b == 2, "sans POL : retour dans le même tour, mouvements rendus");
	g.Drop(1);
	g.NewTurn();
	g.Connect(1);
	a = g.Moves(1);
	Check(a == 4, "sans POL : départ avant le tour, retour après : l'ajout de MPH reste (" .. a .. ")");
end

-- 3. Retour sans départ vu sur cette machine : MPH levait sur Drop_Data[playerID] nil.
do
	local g = NewGame(false);
	local okConnect = pcall(g.Connect, 1);
	local a = g.Moves(1);
	Check(okConnect and a == 2, "retour sans départ vu : pas d'erreur, rien de rendu");
end

-- 4. Fonction native absente.
do
	local g = NewGame(nil);
	g.Drop(1);
	local a = g.Moves(1);
	g.Connect(1);
	local b = g.Moves(1);
	Check(a == 0 and b == 2, "sans Civ6RolloverProxy_SlotGarde : MPH comme avant");
end

if failures > 0 then
	print(failures .. " échec(s)");
	os.exit(1);
end
print("tout est bon");
