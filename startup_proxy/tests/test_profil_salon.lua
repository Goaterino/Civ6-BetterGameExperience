-- Test hors jeu de src/profil_salon.lua, suivi de lignes comme celles que génère zones.rs (bloc_profil).
--   lua startup_proxy/tests/test_profil_salon.lua
local function ReadFile(path)
	local f = assert(io.open(path, "rb"));
	local s = f:read("a");
	f:close();
	return s;
end

local dir = (arg and arg[0] or ""):match("^(.*)[/\\]") or ".";
local RUNTIME = ReadFile(dir .. "/../src/profil_salon.lua");

local failures = 0;
local function Expect(name, ok)
	print((ok and "ok      " or "FAIL    ") .. name);
	if not ok then failures = failures + 1; end
end

-- Horloge simulée : chaque fonction avance le temps de ce qu'elle « coûte ».
local maintenant = 0;
local debuts, zones, journal = {}, {}, {};
local inscrits = {};
local env;
env = {
	pairs = pairs, ipairs = ipairs, pcall = pcall, error = error, type = type, tostring = tostring, math = math, string = string, table = table,
	Civ6Proxy_ProfilDebut = function() table.insert(debuts, maintenant); end,
	Civ6Proxy_ProfilFin = function(nom)
		local d = table.remove(debuts);
		table.insert(zones, { nom, maintenant - d });
		return maintenant - d;
	end,
	Civ6Proxy_Journal = function(t) table.insert(journal, t); end,
	Civ6Proxy_ProfilMarque = function(nom)
		local avant = env.marque;
		env.marque = maintenant;
		if nom == nil or avant == nil then return nil; end
		table.insert(zones, { nom, maintenant - avant });
		return maintenant - avant;
	end,
	Events = {
		GameConfigChanged = {
			Add = function(f) inscrits[f] = true; end,
			Remove = function(f) inscrits[f] = nil; end,
		},
	},
	ContextPtr = { SetShowHandler = function(self, f, x) env.montre, env.montreX = f, x; end },
	SetupParameters = { UpdateVisualization = function(self) maintenant = maintenant + 3000; return self.n; end, Valeur = 4,
		Config_ReadParameterValues = function(self, p) return p.Config; end,
		Config_WriteParameterValues = function(self, p) p.Config = p.Value; return true; end,
		Config_Read = function(self, g, id) return self.cfg[id]; end,
		Config_Write = function(self, g, id, v) self.cfg[id] = v; return true; end },
};
env.Feuille = function(us) maintenant = maintenant + us; return us, "b"; end;
env.Parent = function()
	maintenant = maintenant + 1000;
	env.Feuille(5000);
	env.Feuille(15000);
	return "fini";
end;
env.Erreur = function() maintenant = maintenant + 500; error("boum", 0); end;
env.OnGameConfigChanged = function() return env.Parent(); end;
env.OnShow = function() end;
env.Decouvrir = function()
	env.BeginProfiling();
	maintenant = maintenant + 30000;
	env.ProfileStep("Cache Data");
	maintenant = maintenant + 2000;
	env.ProfileStep("Query Parameters");
	local partie = { Config_ReadParameterValues = env.SetupParameters.Config_ReadParameterValues };
	env.SetupParameters.Config_WriteParameterValues(partie, { ParameterId = "MapSize", Config = "S", Value = { Value = "M" } });
	env.SetupParameters.Config_WriteParameterValues({ PlayerId = 2, Config_ReadParameterValues = partie.Config_ReadParameterValues },
		{ ParameterId = "PlayerColorAlternate", Config = 1, Value = 0 });
	local j3 = { PlayerId = 3, cfg = { LEADER_VALUES = "a", LEADER_DOMAIN = "D" } };
	env.SetupParameters.Config_Write(j3, "Player", "LEADER_VALUES", "Players:Expansion2_Players::LEADER_A,Players:Expansion2_Players::LEADER_B");
	env.SetupParameters.Config_Write(j3, "Player", "LEADER_DOMAIN", "D");
	env.SetupParameters.Config_Write({ PlayerId = 4, cfg = { LEADER_DOMAIN = "D" } }, "Player", "LEADER_DOMAIN", "D");
end;
env.Events.GameConfigChanged.Add(env.OnGameConfigChanged);
local origineConfig = env.OnGameConfigChanged;
local origineShow = env.OnShow;

local genere = [[
if type(Feuille) == "function" then Feuille = Envelopper("Feuille", Feuille); end
if type(Parent) == "function" then Parent = Envelopper("Parent", Parent); end
if type(Erreur) == "function" then Erreur = Envelopper("Erreur", Erreur); end
if type(Decouvrir) == "function" then Decouvrir = Envelopper("Decouvrir", Decouvrir); end
if type(Absente) == "function" then Absente = Envelopper("Absente", Absente); end
if type(OnGameConfigChanged) == "function" then OnGameConfigChanged = Envelopper("OnGameConfigChanged", OnGameConfigChanged); end
if type(OnShow) == "function" then OnShow = Envelopper("OnShow", OnShow); end
Evenement(function() return Events.GameConfigChanged; end, OnGameConfigChanged);
Evenement(function() return Events.Inconnu.Truc; end, OnGameConfigChanged);
Gestionnaire(function(f) ContextPtr:SetShowHandler(f, true); end, OnShow);
journal("profil salon : posé");
]];
assert(load("(function()\n" .. RUNTIME .. "\n" .. genere .. "\nend)();", "@profil", "t", env))();

Expect("fonctions enveloppées", env.Feuille ~= nil and env.OnGameConfigChanged ~= origineConfig);
Expect("absente : rien", env.Absente == nil);
Expect("événement réinscrit avec l'enveloppe", inscrits[env.OnGameConfigChanged] and not inscrits[origineConfig]);
Expect("gestionnaire reposé, arguments gardés", env.montre == env.OnShow and env.montre ~= origineShow and env.montreX == true);
Expect("SetupParameters : méthodes enveloppées, champs gardés",
	env.SetupParameters.Valeur == 4 and env.SetupParameters.UpdateVisualization({ n = 7 }) == 7);

-- Feuille seule, courte : valeurs rendues, pas de résumé.
journal = {};
local a, b = env.Feuille(100);
Expect("valeurs rendues", a == 100 and b == "b");
Expect("appel court : pas de résumé", #journal == 0);

-- Événement : OnGameConfigChanged -> Parent -> Feuille x2, 21 ms en tout.
zones = {};
local r = env.OnGameConfigChanged();
Expect("valeur rendue à travers trois niveaux", r == "fini");
Expect("une zone par appel", #zones == 4 and zones[4][1] == "OnGameConfigChanged" and zones[4][2] == 21000);
local ligne = journal[1] or "";
Expect("résumé de l'appel externe", ligne:find("^profil salon : OnGameConfigChanged 21%.0 ms") ~= nil);
Expect("propre et total par fonction", ligne:find("Feuille 20%.0/20%.0 ms x2") ~= nil and ligne:find("Parent 1%.0/21%.0 ms x1") ~= nil
	and ligne:find("OnGameConfigChanged 0%.0/21%.0 ms x1") ~= nil);
Expect("trié par temps propre", ligne:find("Feuille") < ligne:find("Parent"));

-- Erreur : propagée telle quelle, la pile reste juste.
local ok, err = pcall(env.Erreur);
Expect("erreur propagée", not ok and err == "boum");
journal = {};
env.OnGameConfigChanged();
Expect("après une erreur : même résumé", (journal[1] or ""):find("^profil salon : OnGameConfigChanged 21%.0 ms") ~= nil);

-- Étapes de SetupParameters (BeginProfiling, ProfileStep) : zones et résumé.
journal, zones = {}, {};
env.Decouvrir();
Expect("étapes : une zone par étape", #zones == 10 and zones[1][1] == "étape:Cache Data" and zones[1][2] == 30000
	and zones[2][1] == "étape:Query Parameters" and zones[2][2] == 2000);
Expect("écritures : dans le résumé, valeur lue avant", (journal[1] or ""):find("j2:PlayerColorAlternate 1 %-> 0, partie:MapSize S %-> M$") ~= nil);
Expect("clés écrites : changées ou non, exemple court", (journal[1] or ""):find("écrits : clé LEADER_DOMAIN identique x2, clé LEADER_VALUES changée, clé LEADER_VALUES changée (j3 a -> #73), j2:", 1, true) ~= nil);
Expect("étapes : dans le résumé", (journal[1] or ""):find("étapes : Cache Data 30%.0 ms, Query Parameters 2%.0 ms") ~= nil);

print(failures == 0 and "all passed" or (failures .. " failure(s)"));
os.exit(failures == 0 and 0 or 1);
