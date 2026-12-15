-- Test hors jeu de src/salon_rafraichissement.lua.
--   lua startup_proxy/tests/test_salon_rafraichissement.lua
local function ReadFile(path)
	local f = assert(io.open(path, "rb"));
	local s = f:read("a");
	f:close();
	return s;
end

local dir = (arg and arg[0] or ""):match("^(.*)[/\\]") or ".";
local SOURCE = ReadFile(dir .. "/../src/salon_rafraichissement.lua");

local failures = 0;
local function Expect(name, ok)
	print((ok and "ok      " or "FAIL    ") .. name);
	if not ok then failures = failures + 1; end
end

local function Evenement()
	local e = { f = {} };
	e.Add = function(f) table.insert(e.f, f); end;
	e.Fire = function(...) for _, f in ipairs(e.f) do f(...); end end;
	return e;
end

local function NewSalon()
	local s = { rafraichissements = 0, envois = 0, config = {}, lectures = 0, horloge = 0 };
	local env;
	env = {
		pairs = pairs, ipairs = ipairs, pcall = pcall, error = error, type = type,
		os = { clock = function() return s.horloge; end },
		Events = { GameCoreEventPublishComplete = Evenement(), ModStatusUpdated = Evenement() },
		SetupParameters = {},
	};
	-- Comme le jeu : l'écriture envoie les infos du joueur, puis Config_EndWrite -> GameSetup_ConfigurationChanged.
	env.SetupParameters.SetParameterValue = function(self, p, v)
		if p.Echec then error("écriture impossible", 0); end
		p.Value = v;
		s.config[p.ParameterId] = v;
		if self.PlayerId ~= nil then s.envois = s.envois + 1; end
		env.GameSetup_ConfigurationChanged();
	end;
	env.GameSetup_ConfigurationChanged = function()
		s.rafraichissements = s.rafraichissements + 1;
		s.vu = { couleur = s.config.PlayerColorAlternate, dirigeant = s.config.PlayerLeader };
	end;
	env.GetLocalModVersion = function(id)
		s.lectures = s.lectures + 1;
		return s.versions and s.versions[id];
	end;
	assert(load(SOURCE, "@salon_rafraichissement.lua", "t", env))();
	s.env = env;
	return s;
end

-- Le clic de MPH : couleur puis dirigeant.
local s = NewSalon();
local joueur = { PlayerId = 0 };
local couleur, dirigeant = { ParameterId = "PlayerColorAlternate" }, { ParameterId = "PlayerLeader" };
joueur.SetParameterValue = s.env.SetupParameters.SetParameterValue;
joueur:SetParameterValue(couleur, 0);
joueur:SetParameterValue(dirigeant, "LEADER_X");
Expect("clic : un seul rafraîchissement", s.rafraichissements == 1);
Expect("clic : il part de l'état final", s.vu.couleur == 0 and s.vu.dirigeant == "LEADER_X");
Expect("clic : les deux écritures faites et envoyées", couleur.Value == 0 and dirigeant.Value == "LEADER_X" and s.envois == 2);
s.env.Events.GameCoreEventPublishComplete.Fire();
Expect("clic : rien d'autre à l'image suivante", s.rafraichissements == 1);

-- Sélecteur de couleur : la couleur seule, rafraîchie à l'événement suivant.
s = NewSalon();
joueur.SetParameterValue = s.env.SetupParameters.SetParameterValue;
joueur:SetParameterValue(couleur, 3);
Expect("couleur seule : écrite et envoyée", s.config.PlayerColorAlternate == 3 and s.envois == 1);
Expect("couleur seule : rafraîchissement en attente", s.rafraichissements == 0);
s.env.Events.GameCoreEventPublishComplete.Fire();
Expect("couleur seule : rafraîchie à l'événement suivant", s.rafraichissements == 1 and s.vu.couleur == 3);
s.env.Events.GameCoreEventPublishComplete.Fire();
Expect("couleur seule : une seule fois", s.rafraichissements == 1);

-- Paramètre de partie, autre paramètre de joueur : inchangés.
s = NewSalon();
local partie = { SetParameterValue = s.env.SetupParameters.SetParameterValue };
partie:SetParameterValue({ ParameterId = "PlayerColorAlternate" }, 1);
Expect("paramètre sans joueur : rafraîchi tout de suite", s.rafraichissements == 1);
joueur.SetParameterValue = s.env.SetupParameters.SetParameterValue;
joueur:SetParameterValue({ ParameterId = "PlayerTeam" }, 2);
Expect("autre paramètre de joueur : rafraîchi tout de suite", s.rafraichissements == 2);
s.env.GameSetup_ConfigurationChanged();
Expect("appel direct : rafraîchi tout de suite", s.rafraichissements == 3);

-- Écriture de la couleur en erreur : l'erreur remonte, rien ne reste retenu.
s = NewSalon();
joueur.SetParameterValue = s.env.SetupParameters.SetParameterValue;
local ok, err = pcall(joueur.SetParameterValue, joueur, { ParameterId = "PlayerColorAlternate", Echec = true }, 0);
Expect("erreur : remontée", not ok and err == "écriture impossible");
joueur:SetParameterValue({ ParameterId = "PlayerTeam" }, 2);
Expect("erreur : la suite rafraîchit normalement", s.rafraichissements == 1);

-- GetLocalModVersion : gardée 5 s, oubliée quand les mods changent.
s = NewSalon();
s.versions = { BBG = "6.5" };
local g = s.env.GetLocalModVersion;
Expect("version lue", g("BBG") == "6.5" and s.lectures == 1);
for _ = 1, 5 do g("BBG"); end
Expect("version gardée", s.lectures == 1);
Expect("absente : nil, gardée aussi", g("BBS") == nil and g("BBS") == nil and s.lectures == 2);
Expect("id nil : passé tel quel", g(nil) == nil and s.lectures == 3);
s.versions.BBG = "6.6";
s.horloge = 4;
Expect("avant 5 s : ancienne version", g("BBG") == "6.5");
s.horloge = 5.5;
Expect("après 5 s : relue", g("BBG") == "6.6" and s.lectures == 4);
s.versions.BBG = "6.7";
s.env.Events.ModStatusUpdated.Fire();
Expect("mods changés : relue", g("BBG") == "6.7");

-- Liste des dirigeants permis : un lot d'écritures qui ne change que LEADER_VALUES pendant un
-- rafraîchissement ne demande pas d'autre rafraîchissement.
local function NewLots()
	local s = { demandes = 0, cfg = {}, leaders = {} };
	local env;
	env = {
		pairs = pairs, ipairs = ipairs, pcall = pcall, error = error, type = type,
		Events = { GameCoreEventPublishComplete = Evenement() },
		g_Refreshing = false,
		PlayerConfigurations = {},
		SetupParameters = {},
	};
	local S = env.SetupParameters;
	function S.Config_BeginWrite(self) end
	function S.Config_EndWrite(self) end
	function S.Config_Read(self, g, id) return s.cfg[self.PlayerId or "partie"][id]; end
	function S.Config_Write(self, g, id, v) s.cfg[self.PlayerId or "partie"][id] = v; return true; end
	function S.Config_ClearParameterValues(self, p) s.cfg[self.PlayerId or "partie"][p.ParameterId] = nil; return true; end
	-- Comme PlayerSetupLogic : le dirigeant par appel natif, puis les valeurs annexes par Config_Write.
	env.Player_WriteParameterValues = function(o, p)
		if p.ParameterId == "PlayerLeader" then
			s.leaders[o.PlayerId] = p.Value;
			env.SetupParameters.Config_Write(o, "Player", "LEADER_VALUES", p.Values);
			env.SetupParameters.Config_Write(o, "Player", "CIVILIZATION_TYPE_NAME", p.Civ);
		else
			env.SetupParameters.Config_Write(o, "Player", p.ParameterId, p.Value);
		end
		return true;
	end;
	env.GameSetup_ConfigurationChanged = function() s.demandes = s.demandes + 1; end;
	assert(load(SOURCE, "@salon_rafraichissement.lua", "t", env))();
	for id = 0, 2 do
		s.cfg[id] = { LEADER_VALUES = "A,B,C", CIVILIZATION_TYPE_NAME = "CIV_A" };
		s.leaders[id] = "LEADER_A";
		env.PlayerConfigurations[id] = { GetLeaderTypeName = function() return s.leaders[id]; end };
	end
	s.cfg.partie = {};
	-- Un lot comme UpdateParameters : BeginWrite, écritures, Parameters_Config_EndWrite.
	-- Objets de paramètres : méthodes de la classe par métatable, comme SetupParameters.new.
	s.Lot = function(o, params, effacer, change)
		setmetatable(o, { __index = env.SetupParameters });
		if change == nil then change = true; end
		env.SetupParameters.Config_BeginWrite(o);
		for _, p in ipairs(params) do
			if effacer then env.SetupParameters.Config_ClearParameterValues(o, p);
			elseif o.PlayerId ~= nil then env.Player_WriteParameterValues(o, p);
			else env.SetupParameters.Config_Write(o, "Game", p.ParameterId, p.Value); end
		end
		env.SetupParameters.Config_EndWrite(o, change);
		if change then env.GameSetup_ConfigurationChanged(); end
	end;
	s.env = env;
	return s;
end

local function Dirigeant(valeur, valeurs, civ)
	return { ParameterId = "PlayerLeader", Value = valeur, Values = valeurs, Civ = civ or "CIV_A" };
end

s = NewLots();
s.env.g_Refreshing = true;
s.Lot({ PlayerId = 1 }, { Dirigeant("LEADER_A", "A,C") });
Expect("liste seule pendant un rafraîchissement : écrite, pas d'autre rafraîchissement", s.demandes == 0 and s.cfg[1].LEADER_VALUES == "A,C");
s.Lot({ PlayerId = 2 }, { Dirigeant("LEADER_A", "A,C"), { ParameterId = "PlayerTeam", Value = nil } });
Expect("liste et autre clé identique : pas d'autre rafraîchissement", s.demandes == 0);
s.Lot({ PlayerId = 1 }, { Dirigeant("LEADER_B", "A,B") });
Expect("dirigeant changé : rafraîchissement demandé", s.demandes == 1 and s.leaders[1] == "LEADER_B");
s.Lot({ PlayerId = 2 }, { Dirigeant("LEADER_A", "B", "CIV_Z") });
Expect("autre clé changée : rafraîchissement demandé", s.demandes == 2);
s.Lot({ PlayerId = 0 }, { Dirigeant("LEADER_A", "C"), { ParameterId = "PlayerTeam", Value = 3 } });
Expect("autre paramètre écrit dans le lot : rafraîchissement demandé", s.demandes == 3);
s.Lot({}, { { ParameterId = "MapSize", Value = "M" } });
Expect("paramètre de partie : rafraîchissement demandé", s.demandes == 4);
s.Lot({ PlayerId = 1 }, { { ParameterId = "PlayerTeam" } }, true);
Expect("effacement : rafraîchissement demandé", s.demandes == 5);
s.Lot({ PlayerId = 1 }, { Dirigeant("LEADER_B", "X") }, false, false);
s.env.GameSetup_ConfigurationChanged();
Expect("lot sans changement signalé : rien ne reste pour l'appel suivant", s.demandes == 6);
s.env.g_Refreshing = false;
s.Lot({ PlayerId = 1 }, { Dirigeant("LEADER_B", "Y") });
Expect("hors rafraîchissement : rafraîchissement demandé", s.demandes == 7 and s.cfg[1].LEADER_VALUES == "Y");

print(failures == 0 and "all passed" or (failures .. " failure(s)"));
os.exit(failures == 0 and 0 or 1);
