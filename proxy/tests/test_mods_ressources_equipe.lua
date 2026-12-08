-- Test hors jeu de src/mods/ressources_equipe.lua (ressources vues par les coéquipiers) :
--   lua proxy/tests/test_mods_ressources_equipe.lua
-- Le bloc est chargé après un WorldViewIconsManager.lua minimal : GetNonEmptyAt du jeu ne montre
-- que les ressources de la couche de visibilité du joueur local.

local dir = arg[0]:match("^(.*)[/\\]") or ".";
local f = assert(io.open(dir .. "/../src/mods/ressources_equipe.lua", "rb"));
local BLOCK = f:read("a");
f:close();

local FER, CHEVAUX, BLE = 0, 1, 2;
local RESSOURCES = {
	{ Index = FER, Hash = 100, ResourceType = "RESOURCE_IRON", PrereqTech = "TECH_BRONZE_WORKING" },
	{ Index = CHEVAUX, Hash = 101, ResourceType = "RESOURCE_HORSES", PrereqTech = "TECH_ANIMAL_HUSBANDRY" },
	{ Index = BLE, Hash = 102, ResourceType = "RESOURCE_WHEAT" },
};
local TECHS = { [5] = { TechnologyType = "TECH_BRONZE_WORKING" }, [6] = { TechnologyType = "TECH_ANIMAL_HUSBANDRY" } };

local echecs = 0;
local function check(cond, msg)
	if not cond then
		echecs = echecs + 1;
		print("ÉCHEC : " .. msg);
	end
end

-- Un monde : joueurs { id = { team, vues = { hash = vrai } } }, cases { index = { res, quartier } }.
local function Monde(joueurs, cases, localID)
	local w = { joueurs = joueurs, cases = cases, local_ = localID, ecouteurs = {}, rebuilds = 0, icones = {} };
	local env = setmetatable({}, { __index = _G });
	env.Game = {
		GetLocalPlayer = function() return w.local_; end,
		GetLocalObserver = function() return w.local_; end,
	};
	env.Players = setmetatable({}, { __index = function(_, id)
		local j = w.joueurs[id];
		if j == nil then return nil; end
		return {
			GetTeam = function() return j.team; end,
			GetResources = function() return { IsResourceVisible = function(_, h) return j.vues[h] == true; end }; end,
		};
	end });
	env.PlayerManager = { GetAliveMajorIDs = function()
		local ids = {};
		for id in pairs(w.joueurs) do table.insert(ids, id); end
		table.sort(ids);
		return ids;
	end };
	local function parIndex(i) for _, r in ipairs(RESSOURCES) do if r.Index == i then return r; end end end
	env.GameInfo = {
		Resources = function() local i = 0; return function() i = i + 1; return RESSOURCES[i]; end; end,
		Technologies = TECHS,
		Civics = {},
	};
	env.VisibilityLayerTypes = { RESOURCES = 1 };
	env.RevealedState = { HIDDEN = 0, REVEALED = 1, VISIBLE = 2 };
	env.PlayerVisibilityManager = { GetPlayerVisibility = function(id)
		if id == nil or id < 0 then return nil; end
		local j = w.joueurs[id];
		return {
			GetLayerValue = function(_, _, idx)
				local c = w.cases[idx];
				if c and c.res and j.vues[parIndex(c.res).Hash] then return c.res; end
				return -1;
			end,
			GetState = function() return 2; end,
		};
	end };
	env.Map = { GetPlotByIndex = function(idx)
		local c = w.cases[idx];
		if c == nil then return nil; end
		return {
			GetResourceType = function() return c.res or -1; end,
			GetDistrictType = function() return c.quartier and 1 or -1; end,
			IsCity = function() return false; end,
		};
	end };
	env.GameCapabilities = { HasCapability = function() return true; end };
	env.UI = { IsInGame = function() return true; end };
	env.Events = setmetatable({}, { __index = function(t, nom)
		local e = { Add = function(_, fn) w.ecouteurs[nom] = w.ecouteurs[nom] or {}; table.insert(w.ecouteurs[nom], fn); end };
		e.Add = function(fn) w.ecouteurs[nom] = w.ecouteurs[nom] or {}; table.insert(w.ecouteurs[nom], fn); end;
		rawset(t, nom, e);
		return e;
	end });
	-- Le fichier du jeu, réduit à ce que le bloc appelle.
	env.Rebuild = function() w.rebuilds = w.rebuilds + 1; end;
	env.GetInstanceAt = function(idx) return { idx = idx }; end;
	env.SetResourceIcon = function(inst, _, res, etat) w.icones[inst.idx] = { res = res, etat = etat }; end;
	env.UnloadResourceIconAt = function(idx) w.icones[idx] = nil; end;
	env.ChangeToMidFog = function(idx) env.GetNonEmptyAt(idx, 1); end;
	env.ChangeToVisible = function(idx) env.GetNonEmptyAt(idx, 2); end;
	env.GetPlotIndex = function(x) return x; end;
	env.GetNonEmptyAt = function(idx, etat)
		local vis = env.PlayerVisibilityManager.GetPlayerVisibility(w.local_);
		local r = vis:GetLayerValue(1, idx);
		if r ~= -1 then
			local inst = { idx = idx };
			env.SetResourceIcon(inst, nil, r, etat);
			return inst;
		end
		env.UnloadResourceIconAt(idx);
		return nil;
	end;
	local chunk = assert(load(BLOCK, "ressources_equipe.lua", "t", env));
	chunk();
	w.env = env;
	w.emettre = function(nom, ...)
		for _, fn in ipairs(w.ecouteurs[nom] or {}) do fn(...); end
	end;
	w.dessiner = function()
		for idx in pairs(w.cases) do env.GetNonEmptyAt(idx, 2); end
	end;
	return w;
end

-- 2v2 : 0 et 1 dans l'équipe 0, 2 et 3 dans l'équipe 1.
local function Joueurs()
	return {
		[0] = { team = 0, vues = { [102] = true } },
		[1] = { team = 0, vues = { [102] = true } },
		[2] = { team = 1, vues = { [102] = true, [101] = true } },
		[3] = { team = 1, vues = { [102] = true } },
	};
end
local CASES = { [10] = { res = FER }, [11] = { res = CHEVAUX }, [12] = { res = BLE }, [13] = { res = FER, quartier = true } };

-- 1. Au chargement, le coéquipier voit déjà le fer : icône pâle tout de suite.
do
	local j = Joueurs();
	j[1].vues[100] = true;
	local w = Monde(j, CASES, 0);
	check(w.rebuilds == 1, "chargement : un redessin (" .. w.rebuilds .. ")");
	w.dessiner();
	check(w.icones[10] and w.icones[10].res == FER and w.icones[10].etat == 1, "fer du coéquipier en icône pâle");
	check(w.icones[11] == nil, "chevaux d'un adversaire : rien");
	check(w.icones[12] and w.icones[12].etat == 2, "blé du jeu inchangé");
	check(w.icones[13] == nil, "fer sous un quartier : rien");
end

-- 2. Technologie d'un coéquipier en cours de partie, avant que le cache ne suive.
do
	local w = Monde(Joueurs(), CASES, 0);
	check(w.rebuilds == 0, "rien à montrer au départ");
	w.emettre("ResearchCompleted", 2, 6);
	check(w.rebuilds == 0, "technologie d'un adversaire : rien");
	w.emettre("ResearchCompleted", 1, 5);
	check(w.rebuilds == 1, "technologie du coéquipier : un redessin");
	w.dessiner();
	check(w.icones[10] and w.icones[10].etat == 1, "fer montré dès la technologie");
	w.emettre("ResearchCompleted", 1, 5);
	check(w.rebuilds == 1, "pas deux fois");
	-- Le joueur local apprend la technologie : le jeu montre l'icône pleine.
	w.joueurs[0].vues[100] = true;
	w.dessiner();
	check(w.icones[10].etat == 2, "fer vu par le joueur local : icône du jeu");
end

-- 3. Sans joueur local, ou sans coéquipier : aucune erreur, rien de montré.
do
	local w = Monde(Joueurs(), CASES, -1);
	local ok, err = pcall(w.emettre, "ResearchCompleted", 1, 5);
	check(ok, "sans joueur local : " .. tostring(err));
	check(w.rebuilds == 0, "sans joueur local : rien");
	local seul = { [0] = { team = 0, vues = {} }, [1] = { team = 1, vues = { [100] = true } } };
	local w2 = Monde(seul, CASES, 0);
	w2.emettre("LocalPlayerTurnBegin");
	w2.emettre("ResearchCompleted", 1, 5);
	check(w2.rebuilds == 0, "sans coéquipier : rien");
end

-- 4. Hotseat : le joueur local change, la table repart de zéro.
do
	local j = Joueurs();
	j[1].vues[100] = true;
	local w = Monde(j, CASES, 0);
	w.local_ = 2;
	w.emettre("LocalPlayerChanged", 2, 0);
	w.dessiner();
	check(w.icones[10] == nil, "le fer de l'ancienne équipe n'est plus montré");
end

-- 5. Une source qui n'est ni technologie ni dogme : relue au début du tour.
do
	local w = Monde(Joueurs(), CASES, 0);
	w.joueurs[1].vues[101] = true;
	w.emettre("LocalPlayerTurnBegin");
	check(w.rebuilds == 1, "début de tour : un redessin");
	w.dessiner();
	check(w.icones[11] and w.icones[11].etat == 1, "chevaux du coéquipier montrés");
end

if echecs > 0 then
	print(echecs .. " échec(s)");
	os.exit(1);
end
print("ressources d'équipe : tout est bon");
