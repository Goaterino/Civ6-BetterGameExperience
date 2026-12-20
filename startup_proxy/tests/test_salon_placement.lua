-- Test hors jeu de src/salon_placement.lua (choix de sa place à l'arrivée dans un salon de preset
-- d'équipe) : un hôte et des arrivants simulés sur le même salon, messages privés relayés, swaps
-- exécutés comme le ferait l'hôte.
--   lua startup_proxy/tests/test_salon_placement.lua
local function ReadFile(path)
	local f = assert(io.open(path, "rb"));
	local s = f:read("a");
	f:close();
	return s;
end

local dir = (arg and arg[0] or ""):match("^(.*)[/\\]") or ".";
local BLOC = ReadFile(dir .. "/../src/salon_placement.lua");

local failures = 0;
local function Check(name, ok)
	print((ok and "ok      " or "ECHEC   ") .. name);
	if not ok then failures = failures + 1; end
end

local SS = { SS_OPEN = 0, SS_COMPUTER = 1, SS_CLOSED = 2, SS_TAKEN = 3, SS_OBSERVER = 4 };
local SPEC = "LEADER_SPECTATOR";

-- Salon partagé : `n` emplacements ouverts (0 = hôte), équipes 1-2-2-1..., le reste fermé.
local function NewSalon(n, opts)
	opts = opts or {};
	local S = { joueurs = {}, machines = {}, preset = opts.preset or 9, max = opts.max or 12, decompte = false,
		spectateurDispo = opts.spec ~= false, swaps = {} };
	local MOTIF = { 0, 1, 1, 0, 1, 0, 0, 1 };
	for id = 0, 21 do
		local p = { statut = id < n and SS.SS_OPEN or SS.SS_CLOSED, leader = "LEADER_RANDOM", team = id < n and MOTIF[id + 1] or -1,
			niveau = 1, vals = {}, nom = nil };
		function p:GetCivilizationLevelTypeID() return self.niveau; end
		function p:GetSlotStatus() return self.statut; end
		function p:SetSlotStatus(s) self.statut = s; end
		function p:GetLeaderTypeName() return self.leader; end
		function p:SetLeaderTypeName(l) self.leader = l; end
		function p:GetTeam() return self.team; end
		function p:GetValue(k) return self.vals[k]; end
		function p:SetValue(k, v) self.vals[k] = v; end
		function p:IsLocked() return self.verrou == true; end
		function p:SetMajorCiv() self.niveau = 1; end
		S.joueurs[id] = p;
	end
	S.joueurs[0].statut = SS.SS_TAKEN;
	S.joueurs[0].nom = "hote";

	-- Le swap tel que l'hôte l'exécute (analyses/lobby) : nom réseau et statut échangés, le reste reste.
	function S.swap(de, vers)
		local a, b = S.joueurs[de], S.joueurs[vers];
		a.statut, b.statut = b.statut, a.statut;
		a.nom, b.nom = b.nom, a.nom;
		for _, m in pairs(S.machines) do
			if m.moi == de then m.moi = vers; m.demande = -1; end
		end
	end

	-- Une machine : son environnement, son identifiant local, ses messages.
	function S.machine(nom, moi, hote)
		local m = { nom = nom, moi = moi, hote = hote, demande = -1, journal = {}, reglage = 1, compatible = true,
			popup = nil, recus = {} };
		local chat = nil;
		local NetworkBase = {
			IsGameHost = function() return m.hote; end,
			GetLocalPlayerID = function() return m.moi; end,
			GetGameHostPlayerID = function() return 0; end,
			BroadcastPlayerInfo = function() end,
			RequestPlayerIDChange = function(id) m.demande = id; end,
			GetChangePlayerID = function() return m.demande; end,
			IsPlayerHotJoining = function() return false; end,
			IsPlayerConnected = function() return true; end,
			LaunchGame = function() m.lance = true; end,
		};
		-- Fenêtre unique partagée (PopupDialog du jeu) : boutons et état.
		local Popup = { Controls = { PopupRoot = {} }, PopupControls = {}, ouverte = false };
		function Popup:IsOpen() return self.ouverte; end
		function Popup:Reset() self.PopupControls = {}; self.titre = nil; self.textes = {}; end
		function Popup:AddTitle(t) self.titre = t; end
		function Popup:AddText(t) table.insert(self.textes, t); end
		function Popup:AddButton(texte, f)
			local c = { texte = texte, SetDisabled = function(c, v) c.grise = v; end };
			table.insert(self.PopupControls, { Type = "Button", Control = c, Callback = function() self:Close(); f(); end });
		end
		function Popup:Open() self.ouverte = true; end
		function Popup:Close() self.ouverte = false; end
		function Popup:Bouton(debut)
			for _, v in ipairs(self.PopupControls) do
				if string.sub(v.Control.texte, 1, #debut) == debut then return v; end
			end
		end
		m.popup = Popup;
		local env = setmetatable({
			SlotStatus = SS,
			CivilizationLevelTypes = { CIVILIZATION_LEVEL_FULL_CIV = 1 },
			GameStateTypes = { GAMESTATE_PREGAME = 0 },
			NetPlayerTypes = { INVALID_PLAYERID = -1 },
			PlayerConfigurations = S.joueurs,
			GameConfiguration = {
				GetValue = function(k) if k == "MPH_PRESET" then return S.preset; end end,
				IsSavedGame = function() return false; end,
				GetGameState = function() return 0; end,
			},
			MapConfiguration = { GetMaxMajorPlayers = function() return S.max; end },
			DB = { ConfigurationQuery = function() return S.spectateurDispo and { { LeaderType = SPEC } } or {}; end },
			IsLaunchCountdownActive = function() return S.decompte; end,
			PopupDialog = Popup,
			Network = NetworkBase,
			Events = { MultiplayerChat = { Add = function(f) chat = f; end } },
			BGD = {},
			BGD_Protege = function(f) return function(...) local ok, err = pcall(f, ...); if not ok then error(err, 0); end end; end,
			BGD_Concerne = function() return true; end,
			BGD_AnnonceDe = function() return m.compatible and "1.0" or nil; end,
			BGD_HoteNousVoit = function() return m.compatible; end,
			BGD_JetonDeLHote = function() return S.jeton or "J1"; end,
			BGD_Identite = function(id) return S.joueurs[id].nom or ""; end,
			BGD_Prive = function(texte, id)
				for _, autre in pairs(S.machines) do
					if autre.moi == id then table.insert(autre.recus, { de = m.moi, texte = texte }); end
				end
			end,
			BGD_Journal = function(t) table.insert(m.journal, t); end,
			BGD_Txt = function(cle, ...) return table.concat({ cle, ... }, " "); end,
			Civ6Proxy_ChoixEquipe = function() return m.reglage; end,
		}, { __index = _G });
		env.BGD.version = "1.0";
		assert(load(BLOC, "@salon_placement.lua", "t", env))();
		m.env = env;
		m.tic = function() env.BGD.placement.tic(); end;
		m.livrer = function()
			local recus = m.recus;
			m.recus = {};
			for _, r in ipairs(recus) do chat(r.de, m.moi, r.texte); end
		end;
		m.cliquer = function(debut)
			local b = Popup:Bouton(debut);
			assert(b ~= nil, "bouton " .. debut);
			if b.Control.grise then return false; end
			b.Callback();
			return true;
		end;
		S.machines[nom] = m;
		return m;
	end

	-- Un tour : chaque machine tique, messages livrés, swaps demandés exécutés par l'hôte.
	function S.tour()
		for _, m in pairs(S.machines) do m.tic(); end
		for _, m in pairs(S.machines) do m.livrer(); end
		for _, m in pairs(S.machines) do
			local d = m.demande;
			if d ~= nil and d >= 0 and d ~= m.moi and S.joueurs[d].nom == nil and S.joueurs[d].statut ~= SS.SS_CLOSED then
				table.insert(S.swaps, { m.moi, d });
				S.swap(m.moi, d);
			end
		end
	end

	-- Arrivée : l'emplacement que choisit l'exe (1402729f0) : ouvert 40 > observateur 30 > IA 20.
	function S.arrivee(nom)
		local meilleur, note = nil, -1;
		for id = 0, 21 do
			local p = S.joueurs[id];
			if p.nom == nil then
				local n = (p.statut == SS.SS_OPEN and 40) or (p.statut == SS.SS_OBSERVER and 30) or (p.statut == SS.SS_COMPUTER and 20) or -1;
				if n > note then meilleur, note = id, n; end
			end
		end
		assert(meilleur ~= nil and note > 0, "salon plein");
		S.joueurs[meilleur].statut = SS.SS_TAKEN;
		S.joueurs[meilleur].nom = nom;
		return S.machine(nom, meilleur, false);
	end

	function S.compter(f)
		local n = 0;
		for id = 0, 21 do if f(S.joueurs[id], id) then n = n + 1; end end
		return n;
	end
	return S;
end

local function EstSpec(p) return p.leader == SPEC; end
local function Equipe(S, nom)
	for id = 0, 21 do
		local p = S.joueurs[id];
		if p.nom == nom then return EstSpec(p) and "S" or tostring(p.team + 1), id; end
	end
end

-- Salle d'attente tenue par l'hôte.
do
	local S = NewSalon(4);
	local hote = S.machine("hote", 0, true);
	S.tour();
	Check("hôte : 2 emplacements spectateurs ouverts ajoutés à la fin",
		S.compter(function(p, id) return EstSpec(p) and p.statut == SS.SS_OPEN and id >= 4; end) == 2);
	Check("hôte : places d'équipe libres tenues par une IA",
		S.compter(function(p, id) return id >= 1 and id <= 3 and p.statut == SS.SS_COMPUTER and p.vals.BGE_PLACE_IA ~= nil; end) == 3);
	S.tour();
	Check("hôte : rien de plus au tic suivant", S.compter(function(p) return EstSpec(p); end) == 2);

	-- Trois arrivées dans la même seconde : toutes en salle d'attente, jamais dans une équipe.
	local a = S.arrivee("a");
	local b = S.arrivee("b");
	Check("arrivées en spectateurs (ouvert 40 > IA 20)", Equipe(S, "a") == "S" and Equipe(S, "b") == "S");
	S.tour();
	Check("hôte : salle d'attente refaite (2 libres)", S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_OPEN; end) == 2);
	local c = S.arrivee("c");
	Check("troisième arrivée aussi en spectateur", Equipe(S, "c") == "S");
	S.tour();
	Check("fenêtre ouverte chez chaque arrivant", a.popup.ouverte and b.popup.ouverte and c.popup.ouverte);
	Check("pas de fenêtre chez l'hôte", not hote.popup.ouverte);
	Check("boutons : équipe 1 (0/2), équipe 2 (0/2), spectateur",
		a.popup:Bouton("LOC_BGD_PLACEMENT_EQUIPE 1 1 2") ~= nil and a.popup:Bouton("LOC_BGD_PLACEMENT_EQUIPE 2 0 2") ~= nil
		and a.popup:Bouton("LOC_BGD_PLACEMENT_SPECTATEUR") ~= nil);

	-- a et b veulent la dernière place de l'équipe 1 au même moment : l'hôte les traite l'un après
	-- l'autre, b est refusé et retrouve la fenêtre.
	a.cliquer("LOC_BGD_PLACEMENT_EQUIPE 1");
	b.cliquer("LOC_BGD_PLACEMENT_EQUIPE 1");
	S.tour();  -- demandes livrées à l'hôte
	S.tour();  -- réponses livrées, swap
	Check("a dans l'équipe 1", Equipe(S, "a") == "1");
	S.tour();
	S.tour();
	Check("b refusé, fenêtre revenue avec le motif", b.popup.ouverte and b.popup.textes[1] == "LOC_BGD_PLACEMENT_PRISE");
	Check("équipe 1 pleine : bouton grisé chez b", b.popup:Bouton("LOC_BGD_PLACEMENT_EQUIPE 1").Control.grise == true);
	b.cliquer("LOC_BGD_PLACEMENT_EQUIPE 2");
	c.cliquer("LOC_BGD_PLACEMENT_EQUIPE 2");
	for _ = 1, 4 do S.tour(); end
	Check("b et c dans l'équipe 2", Equipe(S, "b") == "2" and Equipe(S, "c") == "2");
	Check("spectateurs IA laissés par les swaps fermés",
		S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_COMPUTER; end) == 0);
	Check("plus d'IA tenue : toutes les places d'équipe prises",
		S.compter(function(p) return p.statut == SS.SS_COMPUTER; end) == 0);
	Check("toujours 2 emplacements d'attente libres", S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_OPEN; end) == 2);

	-- Déjà dans l'équipe choisie : rien n'est demandé.
	local avant = #S.swaps;
	c.popup:Open();
	c.popup.PopupControls = {};
	c.env.PopupDialog:AddButton("LOC_BGD_PLACEMENT_EQUIPE 2", function() end);
	S.tour();
	Check("déjà placé : pas de nouveau swap", #S.swaps == avant);

	-- Lancement : IA tenues et emplacements d'attente libres fermés.
	hote.env.Network.LaunchGame();
	Check("lancement : passé au vrai LaunchGame", hote.lance == true);
	Check("lancement : emplacements d'attente libres fermés",
		S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_OPEN; end) == 0);
	S.tour();
	Check("après le lancement : plus rien recréé", S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_OPEN; end) == 0);
end

-- Spectateurs : limite de 4, et équipe -> spectateur.
do
	local S = NewSalon(4);
	local hote = S.machine("hote", 0, true);
	S.tour();
	local m = {};
	for i = 1, 5 do
		m[i] = S.arrivee("s" .. i);
		S.tour();
	end
	S.tour();
	for i = 1, 5 do
		m[i].cliquer("LOC_BGD_PLACEMENT_SPECTATEUR");
		S.tour();
		S.tour();
	end
	S.tour();  -- le refus rouvre la fenêtre au tic suivant
	local refus = 0;
	for i = 1, 5 do
		if m[i].popup.ouverte and m[i].popup.textes[1] == "LOC_BGD_PLACEMENT_PRISE" then refus = refus + 1; end
	end
	Check("5e spectateur refusé (4 au plus)", refus == 1);
	m[5].cliquer("LOC_BGD_PLACEMENT_EQUIPE 2");
	for _ = 1, 3 do S.tour(); end
	Check("le 5e passe dans l'équipe 2", Equipe(S, "s5") == "2");
	-- Retour en spectateur : refusé (4 spectateurs), puis l'un d'eux part dans l'équipe 1.
	m[1].popup:Close();
	m[1].env.BGD.placement.tic();
	S.tour();
	Check("hôte garde 2 places d'attente", S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_OPEN; end) == 2);
	Check("place d'équipe laissée libre puis retenue par une IA", S.compter(function(p) return p.statut == SS.SS_COMPUTER; end) >= 1);
end

-- Sans place d'attente possible (taille de carte) : rien n'est tenu, les arrivants entrent en équipe.
do
	local S = NewSalon(4, { max = 4 });
	S.machine("hote", 0, true);
	S.tour();
	Check("carte pleine : pas d'IA tenue", S.compter(function(p) return p.statut == SS.SS_COMPUTER; end) == 0);
	local a = S.arrivee("a");
	S.tour();
	Check("carte pleine : arrivée en équipe, fenêtre quand même", Equipe(S, "a") ~= "S" and a.popup.ouverte);
end

-- Fonction coupée ou preset hors équipe : la salle d'attente est rendue.
do
	local S = NewSalon(4);
	local hote = S.machine("hote", 0, true);
	S.tour();
	S.preset = 0;
	S.tour();
	Check("preset hors équipe : IA tenues rouvertes", S.compter(function(p) return p.statut == SS.SS_COMPUTER; end) == 0
		and S.compter(function(p, id) return id >= 1 and id <= 3 and p.statut == SS.SS_OPEN; end) == 3);
	Check("preset hors équipe : emplacements d'attente fermés", S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_OPEN; end) == 0);
	S.preset = 9;
	hote.reglage = 0;
	S.tour();
	Check("réglage coupé chez l'hôte : rien", S.compter(function(p) return EstSpec(p) and p.statut ~= SS.SS_CLOSED; end) == 0);
	S = NewSalon(4, { spec = false });
	S.machine("hote", 0, true);
	S.tour();
	Check("sans Better Spectator Mod : rien", S.compter(function(p) return p.statut == SS.SS_COMPUTER or EstSpec(p); end) == 0);
end

-- Draft de MPH (swap bloqué par son interface) : rien ne bouge, pas de fenêtre.
do
	local S = NewSalon(4);
	local hote = S.machine("hote", 0, true);
	S.tour();
	local a = S.arrivee("a");
	hote.env.g_disabled_slot_settings = true;
	a.env.g_disabled_slot_settings = true;
	S.tour();
	Check("draft : pas de fenêtre", not a.popup.ouverte);
	Check("draft : salle d'attente pas refaite", S.compter(function(p) return EstSpec(p) and p.statut == SS.SS_OPEN; end) == 1);
	hote.env.g_disabled_slot_settings = nil;
	a.env.g_disabled_slot_settings = nil;
	S.tour();
	Check("draft fini : fenêtre", a.popup.ouverte);
end

-- Arrivant : pas de fenêtre sans hôte compatible, ni avec le réglage coupé.
do
	local S = NewSalon(4);
	S.machine("hote", 0, true);
	S.tour();
	local a = S.arrivee("a");
	a.compatible = false;
	S.tour();
	Check("hôte d'une autre version : pas de fenêtre", not a.popup.ouverte);
	a.compatible = true;
	a.reglage = 0;
	S.tour();
	Check("réglage coupé chez l'arrivant : pas de fenêtre", not a.popup.ouverte);
	a.reglage = 1;
	S.tour();
	Check("réglage rétabli : fenêtre", a.popup.ouverte);
	-- L'hôte ne répond pas : la demande est abandonnée et la fenêtre revient.
	a.cliquer("LOC_BGD_PLACEMENT_EQUIPE 1");
	S.machines.hote.recus = {};  -- demande perdue
	for _ = 1, 21 do a.tic(); end
	Check("sans réponse : fenêtre revenue", a.popup.ouverte and a.popup.textes[1] == "LOC_BGD_PLACEMENT_SANS_REPONSE");
	-- Réponse reçue mais swap jamais fait : demande annulée.
	a.cliquer("LOC_BGD_PLACEMENT_EQUIPE 1");
	S.machines.hote.livrer();
	-- La réponse de l'hôte arrive chez a, mais le swap n'est pas exécuté.
	a.livrer();
	Check("swap demandé", a.demande >= 0);
	for _ = 1, 21 do a.tic(); end
	Check("swap jamais fait : demande annulée", a.demande == -1 and a.popup.ouverte);
end

if failures > 0 then
	print(failures .. " échec(s)");
	os.exit(1);
end
print("tout est bon");
