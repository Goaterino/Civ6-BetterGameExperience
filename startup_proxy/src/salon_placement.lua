-- ===========================================================================
-- BetterGameExperience : choix de sa place à l'arrivée dans le salon d'un preset d'équipe de MPH
-- (CWC 1, Squadrons CivFR 3, CPL Premier League 4, PPL Duel 8, PPL Team 9). Ajouté au bloc du
-- salon (salon_texte.rs), après salon.lua dont il reprend les fonctions locales. Réglage
-- choix_equipe (Civ6Proxy_ChoixEquipe), celui de chaque machine pour son rôle : l'hôte tient la
-- salle d'attente, l'arrivant voit la fenêtre. Le minuteur du salon (environ 0,5 s) le fait tourner.
--
-- Pas d'arrivée sans emplacement : l'hôte en attribue un à la connexion, avant tout message
-- (exe, CreateNetPlayer 140812f90 puis NetWelcome ; -1 = NetJoinRefused). Le rappel qui le choisit
-- (1402729f0, exe 1.0.12.54) note chaque emplacement 0 à 21 et prend la meilleure note, le plus
-- petit numéro à égalité : réservé à l'identité de l'arrivant 60, pris sans nom 50, ouvert 40,
-- observateur 30, IA 20, pris par un autre nom 10, fermé jamais (analyses/lobby/README.md).
--
-- La salle d'attente (hôte) : tant que le preset est d'équipe, que Better Spectator Mod fournit
-- LEADER_SPECTATOR et que la fonction est active chez l'hôte,
--   - ATTENTE_LIBRES emplacements spectateurs ouverts restent libres, ajoutés à la fin du salon ;
--   - les emplacements d'équipe libres sont tenus par une IA (marque BGE_PLACE_IA) : un arrivant
--     prend donc un emplacement spectateur (40) plutôt qu'une place d'équipe (20) ;
--   - un spectateur IA, laissé par un swap vers une équipe (le swap échange les statuts), est fermé,
--     comme les emplacements spectateurs libres en trop créés par nous (marque BGE_PLACE_ATTENTE).
-- Au lancement (Network.LaunchGame), les IA tenues et les emplacements d'attente libres sont
-- fermés ; si la fonction se coupe, les IA tenues redeviennent ouvertes.
--
-- Le choix (arrivant) : une fois que l'hôte, à notre version, nous voit (son verdict porte notre
-- jeton), une fenêtre propose « Équipe 1 », « Équipe 2 » et « Spectateur », grisés sans place.
-- Le choix part à l'hôte en message privé caché « .bgd_place <1|2|S> <n> ». L'hôte traite les
-- demandes une par une, dans l'ordre reçu, et réserve la place attribuée : deux demandes ne
-- reçoivent jamais la même. Il répond « .bgd_place_ok <n> <emplacement> » ou
-- « .bgd_place_non <n> » (plus de place, ou SPECTATEURS_MAX spectateurs ayant choisi). L'arrivant
-- fait alors le swap (Network.RequestPlayerIDChange), accepté par l'hôte sans accord puisque la
-- place n'a pas de joueur. Sans swap au bout de DELAI tics, la demande est annulée (une demande
-- refusée ne s'efface jamais seule) et la fenêtre revient. Rien ne passe par les configurations de
-- joueur : pas de course entre deux écritures du même emplacement (analyses/lobby, L1 et L4).
-- Dans sa propre fonction : le bloc du salon est près de la limite de registres de HavokScript.
-- ===========================================================================
(function()
local function BGD_Placement(api)
	local SS = SlotStatus;
	local PRESETS = { [1] = true, [3] = true, [4] = true, [8] = true, [9] = true };
	local SPEC = "LEADER_SPECTATOR";
	local MAX_ID = 22;          -- le rappel de l'exe ne regarde que les emplacements 0 à 21
	local ATTENTE_LIBRES = 2;   -- emplacements spectateurs libres tenus par l'hôte
	local SPECTATEURS_MAX = 4;  -- joueurs ayant choisi « Spectateur » (la limite de BSM)
	local DELAI = 20;           -- tics du minuteur (environ 10 s)
	local DEMANDE, OUI, NON = ".bgd_place ", ".bgd_place_ok ", ".bgd_place_non ";
	local CLE_IA, CLE_ATTENTE = "BGE_PLACE_IA", "BGE_PLACE_ATTENTE";

	local P = {
		jeton = nil,       -- jeton de l'hôte du salon suivi : un autre, c'est un autre salon
		actif = false,     -- hôte : la salle d'attente est tenue
		lance = false,     -- hôte : partie lancée, plus rien à tenir
		reserves = {},     -- hôte : emplacement -> { choix, tics } attribué, swap attendu
		spectateurs = {},  -- hôte : identité -> true, a choisi « Spectateur »
		propose = false,   -- arrivant : fenêtre déjà montrée dans ce salon
		note = nil,        -- arrivant : texte à ajouter à la prochaine fenêtre
		numero = 0,        -- arrivant : numéro de la dernière demande
		demande = nil,     -- arrivant : { numero, choix, cible, tics }
		bouton = nil,      -- arrivant : un bouton de notre fenêtre, pour la reconnaître
		signature = nil,   -- arrivant : places montrées par la fenêtre ouverte
	};
	local modifies = 0;
	local spectateurDispo = nil;

	local function Cfg(id) return PlayerConfigurations[id]; end
	local function Majeur(pc)
		return pc ~= nil and pc:GetCivilizationLevelTypeID() == CivilizationLevelTypes.CIVILIZATION_LEVEL_FULL_CIV;
	end
	local function Spec(pc) return pc:GetLeaderTypeName() == SPEC; end
	local function Verrou(pc) return pc.IsLocked ~= nil and pc:IsLocked() == true; end
	local function Max()
		local n = MAX_ID;
		if MapConfiguration ~= nil and MapConfiguration.GetMaxMajorPlayers ~= nil then
			local m = MapConfiguration.GetMaxMajorPlayers();
			if type(m) == "number" and m < n then n = m; end
		end
		return n;
	end
	local function Invalide()
		return (NetPlayerTypes ~= nil and NetPlayerTypes.INVALID_PLAYERID) or -1;
	end

	-- Rôle d'un emplacement : "equipe" et son équipe (0 ou 1), "spec", ou nil.
	local function Role(id)
		local pc = Cfg(id);
		if not Majeur(pc) then return nil; end
		local s = pc:GetSlotStatus();
		if Spec(pc) then
			if s == SS.SS_OPEN or s == SS.SS_TAKEN then return "spec"; end
			return nil;
		end
		if s ~= SS.SS_OPEN and s ~= SS.SS_COMPUTER and s ~= SS.SS_TAKEN then return nil; end
		local t = pc:GetTeam();
		if t == 0 or t == 1 then return "equipe", t; end
		return nil;
	end

	-- Place libre : sans joueur (ouverte, ou IA pour une équipe), pas verrouillée, pas réservée.
	local function Libre(id)
		local pc = Cfg(id);
		local s = pc:GetSlotStatus();
		return (s == SS.SS_OPEN or s == SS.SS_COMPUTER) and not Verrou(pc) and P.reserves[id] == nil;
	end

	local function Etat()
		local e = { equipes = { [0] = { libres = {}, humains = 0, total = 0 }, [1] = { libres = {}, humains = 0, total = 0 } },
			specLibres = {}, specChoisis = 0 };
		for id = 0, Max() - 1 do
			local r, t = Role(id);
			local pris = r ~= nil and Cfg(id):GetSlotStatus() == SS.SS_TAKEN;
			if r == "equipe" then
				local q = e.equipes[t];
				q.total = q.total + 1;
				if pris then
					q.humains = q.humains + 1;
				elseif Libre(id) then
					table.insert(q.libres, id);
				end
			elseif r == "spec" then
				if pris then
					if P.spectateurs[api.identite(id)] then e.specChoisis = e.specChoisis + 1; end
				elseif Libre(id) then
					table.insert(e.specLibres, id);
				end
			end
		end
		return e;
	end

	-- Partie neuve d'un preset d'équipe, encore dans le salon.
	local function Preset()
		if GameConfiguration.IsSavedGame ~= nil and GameConfiguration.IsSavedGame() then return false; end
		if GameStateTypes ~= nil and GameConfiguration.GetGameState ~= nil
			and GameConfiguration.GetGameState() ~= GameStateTypes.GAMESTATE_PREGAME then
			return false;
		end
		return PRESETS[GameConfiguration.GetValue("MPH_PRESET")] == true;
	end

	local function SpectateurDisponible()
		if spectateurDispo == nil then
			local ok, r = pcall(DB.ConfigurationQuery, "SELECT LeaderType FROM Players WHERE LeaderType = ?1 LIMIT 1", SPEC);
			spectateurDispo = ok and r ~= nil and r[1] ~= nil;
			if not spectateurDispo then
				api.journal("LEADER_SPECTATOR absent (Better Spectator Mod inactif) : pas de salle d'attente");
			end
		end
		return spectateurDispo;
	end

	-- Compte à rebours du lancement, ou draft de MPH (swap et type d'emplacement bloqués par son
	-- interface, g_disabled_slot_settings) : on ne touche pas aux emplacements.
	local function Decompte()
		return (type(IsLaunchCountdownActive) == "function" and IsLaunchCountdownActive() == true)
			or g_disabled_slot_settings == true;
	end

	-- ======================================================================= hôte

	local function Diffuser(id)
		Network.BroadcastPlayerInfo(id);
		modifies = modifies + 1;
	end

	local function Fermer(id)
		local pc = Cfg(id);
		pc:SetSlotStatus(SS.SS_CLOSED);
		pc:SetValue(CLE_ATTENTE, nil);
		pc:SetValue(CLE_IA, nil);
		Diffuser(id);
	end

	-- Le salon de MPH (ou du jeu) redessiné après nos changements, comme après son « Ajouter un joueur ».
	local function Rafraichir()
		if modifies == 0 then return; end
		modifies = 0;
		if type(UpdateAllPlayerEntries) == "function" then pcall(UpdateAllPlayerEntries); end
		if Controls ~= nil and Controls.PlayerListStack ~= nil and type(SortPlayerListStack) == "function" then
			pcall(function() Controls.PlayerListStack:SortChildren(SortPlayerListStack); end);
		end
		if type(CheckTeamsValid) == "function" then pcall(CheckTeamsValid); end
		if Controls ~= nil and Controls.PlayerListStack ~= nil then
			pcall(function() Controls.PlayerListStack:CalculateSize(); end);
		end
		if Controls ~= nil and Controls.PlayersScrollPanel ~= nil then
			pcall(function() Controls.PlayersScrollPanel:CalculateSize(); end);
		end
	end

	-- Un emplacement spectateur ouvert de plus, à la fin du salon : le premier fermé après le dernier
	-- emplacement utilisé, sinon le premier fermé. nil s'il n'y en a plus (taille de carte).
	local function NouvelleAttente()
		local max, dernier = Max(), -1;
		for id = 0, max - 1 do
			local pc = Cfg(id);
			if pc ~= nil and pc:GetSlotStatus() ~= SS.SS_CLOSED then dernier = id; end
		end
		local choisi, premier = nil, nil;
		for id = 0, max - 1 do
			local pc = Cfg(id);
			if pc ~= nil and pc:GetSlotStatus() == SS.SS_CLOSED and not Verrou(pc) then
				if id > dernier then
					choisi = id;
					break;
				end
				premier = premier or id;
			end
		end
		choisi = choisi or premier;
		if choisi == nil then return nil; end
		local pc = Cfg(choisi);
		pc:SetSlotStatus(SS.SS_OPEN);
		if not Majeur(pc) and pc.SetMajorCiv ~= nil then pc:SetMajorCiv(); end
		pc:SetLeaderTypeName(SPEC);
		pc:SetValue(CLE_ATTENTE, 1);
		Diffuser(choisi);
		return choisi;
	end

	-- Salle d'attente rendue : spectateurs IA et places d'attente libres fermés, IA tenues rouvertes
	-- (fermées au lancement).
	local function Rendre(lancement)
		for id = 0, Max() - 1 do
			local pc = Cfg(id);
			if pc ~= nil then
				local s = pc:GetSlotStatus();
				if s == SS.SS_COMPUTER and pc:GetValue(CLE_IA) ~= nil then
					if lancement then
						Fermer(id);
					else
						pc:SetValue(CLE_IA, nil);
						pc:SetSlotStatus(SS.SS_OPEN);
						Diffuser(id);
					end
				elseif Majeur(pc) and Spec(pc) and (s == SS.SS_COMPUTER or (s == SS.SS_OPEN and pc:GetValue(CLE_ATTENTE) ~= nil)) then
					Fermer(id);
				end
			end
		end
	end

	local function HoteActif()
		return api.actif() and api.concerne() and Network.IsGameHost() and Preset() and SpectateurDisponible();
	end

	local function HoteTic()
		if P.lance then return; end
		if not HoteActif() then
			if P.actif then
				P.actif = false;
				P.reserves = {};
				Rendre(false);
				Rafraichir();
				api.journal("salle d'attente rendue");
			end
			return;
		end
		if Decompte() then return; end
		if not P.actif then
			P.actif = true;
			api.journal("salle d'attente tenue");
		end
		for id, r in pairs(P.reserves) do
			r.tics = r.tics - 1;
			if r.tics <= 0 or Cfg(id):GetSlotStatus() == SS.SS_TAKEN then
				P.reserves[id] = nil;
			end
		end
		-- Spectateurs IA laissés par un swap vers une équipe.
		for id = 0, Max() - 1 do
			local pc = Cfg(id);
			if Majeur(pc) and Spec(pc) and pc:GetSlotStatus() == SS.SS_COMPUTER then
				Fermer(id);
			end
		end
		local e = Etat();
		local libres = #e.specLibres;
		while libres < ATTENTE_LIBRES and NouvelleAttente() ~= nil do
			libres = libres + 1;
		end
		for i = #e.specLibres, 1, -1 do
			if libres <= ATTENTE_LIBRES then break; end
			local id = e.specLibres[i];
			if Cfg(id):GetValue(CLE_ATTENTE) ~= nil then
				Fermer(id);
				libres = libres - 1;
			end
		end
		-- Places d'équipe libres tenues par une IA tant qu'un arrivant a une place d'attente.
		for id = 0, Max() - 1 do
			local r = Role(id);
			if r == "equipe" then
				local pc = Cfg(id);
				local s = pc:GetSlotStatus();
				if libres > 0 and s == SS.SS_OPEN and not Verrou(pc) then
					pc:SetSlotStatus(SS.SS_COMPUTER);
					pc:SetValue(CLE_IA, 1);
					Diffuser(id);
				elseif libres == 0 and s == SS.SS_COMPUTER and pc:GetValue(CLE_IA) ~= nil then
					pc:SetValue(CLE_IA, nil);
					pc:SetSlotStatus(SS.SS_OPEN);
					Diffuser(id);
				end
			end
		end
		if modifies > 0 then
			api.journal(modifies .. " emplacement(s) mis à jour");
		end
		Rafraichir();
	end

	-- Une demande, traitée seule : la place réservée ne sera donnée à aucune autre.
	local function HoteDemande(de, choix, numero)
		local function Non(raison)
			api.prive(NON .. numero, de);
			api.journal("demande " .. choix .. " de " .. de .. " refusée : " .. raison);
		end
		if P.lance or not HoteActif() or Decompte() then return Non("salle d'attente inactive"); end
		local r, t = Role(de);
		local e = Etat();
		local cible = nil;
		if choix == "S" then
			-- Un arrivant est déjà sur un emplacement spectateur (la salle d'attente) : son choix compte
			-- quand même dans la limite.
			if not (r == "spec" and P.spectateurs[api.identite(de)]) then
				local n = e.specChoisis;
				for _, x in pairs(P.reserves) do
					if x.choix == "S" then n = n + 1; end
				end
				if n >= SPECTATEURS_MAX then return Non(SPECTATEURS_MAX .. " spectateurs"); end
			end
			cible = r == "spec" and de or (e.specLibres[1] or NouvelleAttente());
		else
			local k = tonumber(choix) - 1;
			if r == "equipe" and t == k then
				cible = de;
			else
				cible = e.equipes[k].libres[1];
			end
		end
		if cible == nil then return Non("plus de place"); end
		P.spectateurs[api.identite(de)] = (choix == "S") or nil;
		if cible ~= de then
			P.reserves[cible] = { choix = choix, tics = DELAI };
		end
		api.prive(OUI .. numero .. " " .. cible, de);
		api.journal("demande " .. choix .. " de " .. de .. " : emplacement " .. cible);
		Rafraichir();
	end

	-- ======================================================================= arrivant

	local function ClientActif()
		local moi = Network.GetLocalPlayerID();
		return api.actif() and api.concerne() and not Network.IsGameHost() and Preset() and not Decompte()
			and not (Network.IsPlayerHotJoining ~= nil and Network.IsPlayerHotJoining(moi))
			and api.hoteCompatible();
	end

	-- Notre fenêtre est-elle ouverte ? PopupDialog est une table unique, partagée avec le salon : on
	-- la reconnaît à un de nos boutons.
	local function Notre()
		local p = PopupDialog;
		if p == nil or P.bouton == nil or p.Controls == nil or not p:IsOpen() then return false; end
		for _, v in ipairs(p.PopupControls or {}) do
			if v.Control == P.bouton then return true; end
		end
		return false;
	end

	local function MaPlace()
		return Role(Network.GetLocalPlayerID());
	end

	local function Places()
		local e = Etat();
		local r, t = MaPlace();
		local possible = {
			["1"] = #e.equipes[0].libres > 0 or (r == "equipe" and t == 0),
			["2"] = #e.equipes[1].libres > 0 or (r == "equipe" and t == 1),
			S = #e.specLibres > 0 or r == "spec",
		};
		local sig = table.concat({ e.equipes[0].humains, e.equipes[0].total, e.equipes[1].humains, e.equipes[1].total,
			tostring(possible["1"]), tostring(possible["2"]), tostring(possible.S) }, ",");
		return e, possible, sig;
	end

	local Ouvrir;

	local function Choisir(choix)
		P.signature = nil;
		-- Déjà dans l'équipe choisie : rien. « Spectateur » depuis la salle d'attente part quand même à
		-- l'hôte, qui tient le compte des spectateurs.
		local r, t = MaPlace();
		if choix ~= "S" and r == "equipe" and t == tonumber(choix) - 1 then
			api.journal("déjà dans l'équipe " .. choix);
			return;
		end
		P.numero = P.numero + 1;
		P.demande = { numero = P.numero, choix = choix, tics = DELAI };
		api.prive(DEMANDE .. choix .. " " .. P.numero, Network.GetGameHostPlayerID());
		api.journal("demande " .. choix .. " envoyée à l'hôte");
	end

	Ouvrir = function(note)
		local p = PopupDialog;
		if p == nil then return false; end
		if p.Controls == nil then p:new("BGD_Placement"); end
		if p.Controls == nil or p.Controls.PopupRoot == nil or p:IsOpen() then return false; end
		local e, possible, sig = Places();
		p:Reset();
		p:AddTitle(api.txt("LOC_BGD_PLACEMENT_TITRE"));
		if note ~= nil then p:AddText(api.txt(note)); end
		p:AddText(api.txt("LOC_BGD_PLACEMENT_TEXTE"));
		local actifs = 0;
		P.bouton = nil;
		local function Bouton(texte, choix)
			p:AddButton(texte, function()
				local ok, err = pcall(Choisir, choix);
				if not ok then api.journal("erreur : " .. tostring(err)); end
			end);
			local b = p.PopupControls[#p.PopupControls];
			local c = b and b.Control;
			P.bouton = P.bouton or c;
			if possible[choix] then
				actifs = actifs + 1;
			elseif c ~= nil and c.SetDisabled ~= nil then
				c:SetDisabled(true);
			end
		end
		for k = 0, 1 do
			local q = e.equipes[k];
			Bouton(api.txt("LOC_BGD_PLACEMENT_EQUIPE", k + 1, q.humains, q.total), tostring(k + 1));
		end
		Bouton(api.txt("LOC_BGD_PLACEMENT_SPECTATEUR"), "S");
		if actifs == 0 then
			p:AddButton(api.txt("LOC_BGD_RAPPORT_FERMER"), function() P.signature = nil; end, PopupDialog.COMMAND_CANCEL);
		end
		p:Open();
		P.signature = sig;
		P.vueNote = note;
		return true;
	end

	local function ClientOui(numero, cible)
		local d = P.demande;
		if d == nil or d.numero ~= numero or d.cible ~= nil then return; end
		local moi = Network.GetLocalPlayerID();
		if cible == moi then
			P.demande = nil;
			return;
		end
		d.cible = cible;
		d.tics = DELAI;
		Network.RequestPlayerIDChange(cible);
		api.journal("place " .. cible .. " attribuée, swap demandé");
	end

	local function ClientNon(numero)
		local d = P.demande;
		if d == nil or d.numero ~= numero then return; end
		P.demande = nil;
		P.note = "LOC_BGD_PLACEMENT_PRISE";
		P.propose = false;
		api.journal("demande " .. d.choix .. " refusée par l'hôte");
	end

	local function ClientTic()
		if not ClientActif() then
			if Notre() then PopupDialog:Close(); end
			P.signature = nil;
			return;
		end
		local moi = Network.GetLocalPlayerID();
		local d = P.demande;
		if d ~= nil then
			if d.cible ~= nil and moi == d.cible then
				P.demande = nil;
				api.journal("placé à l'emplacement " .. moi);
				-- Comme après le bouton de swap de MPH, sa version annoncée sous notre nouvel
				-- emplacement (analyses/lobby, swap pendant une arrivée, point 4).
				if type(SendVersion) == "function" then pcall(SendVersion); end
				return;
			end
			d.tics = d.tics - 1;
			if d.tics <= 0 then
				if d.cible ~= nil and Network.GetChangePlayerID ~= nil and Network.GetChangePlayerID(moi) == d.cible then
					Network.RequestPlayerIDChange(Invalide());
				end
				P.demande = nil;
				P.note = d.cible ~= nil and "LOC_BGD_PLACEMENT_PRISE" or "LOC_BGD_PLACEMENT_SANS_REPONSE";
				P.propose = false;
				api.journal("demande " .. d.choix .. " sans suite" .. (d.cible ~= nil and " (swap non fait)" or " (pas de réponse)"));
			end
			return;
		end
		if not P.propose then
			if Ouvrir(P.note) then
				P.propose = true;
				P.note = nil;
			end
		elseif P.signature ~= nil and Notre() then
			-- Places changées pendant que la fenêtre est ouverte : boutons et compteurs refaits.
			local _, _, sig = Places();
			if sig ~= P.signature then
				PopupDialog:Close();
				Ouvrir(P.vueNote);
			end
		end
	end

	-- ======================================================================= commun

	local function Tic()
		local j = api.jeton();
		if j ~= P.jeton then
			P.jeton = j;
			P.lance = false;
			P.reserves = {};
			P.spectateurs = {};
			P.propose = false;
			P.note = nil;
			P.demande = nil;
			spectateurDispo = nil;
		end
		if Network.IsGameHost() then
			HoteTic();
		else
			ClientTic();
		end
	end

	-- Messages cachés « .bgd_place » (Events.MultiplayerChat, sur chaque machine).
	local function Chat(de, vers, texte)
		if type(texte) ~= "string" or string.sub(texte, 1, 10) ~= ".bgd_place" then return; end
		if de == Network.GetLocalPlayerID() then return; end
		if string.sub(texte, 1, #DEMANDE) == DEMANDE then
			if not Network.IsGameHost() then return; end
			local choix, numero = string.match(string.sub(texte, #DEMANDE + 1), "^([12S]) (%d+)$");
			if choix ~= nil then HoteDemande(de, choix, numero); end
		elseif de == Network.GetGameHostPlayerID() then
			if string.sub(texte, 1, #OUI) == OUI then
				local numero, cible = string.match(string.sub(texte, #OUI + 1), "^(%d+) (%d+)$");
				if numero ~= nil then ClientOui(tonumber(numero), tonumber(cible)); end
			elseif string.sub(texte, 1, #NON) == NON then
				local numero = string.match(string.sub(texte, #NON + 1), "^(%d+)$");
				if numero ~= nil then ClientNon(tonumber(numero)); end
			end
		end
	end

	-- Juste avant Network.LaunchGame : plus d'IA tenues ni de places d'attente libres.
	local function Lancement()
		if not Network.IsGameHost() or not P.actif then return; end
		P.actif = false;
		P.lance = true;
		Rendre(true);
		api.journal("lancement : " .. modifies .. " emplacement(s) fermé(s)");
		Rafraichir();
	end

	return { tic = Tic, chat = Chat, lancement = Lancement };
end

-- Branchement dans le bloc du salon (fonctions locales de salon.lua). Hors du salon (tests), rien.
if BGD ~= nil and BGD_Protege ~= nil and BGD_Concerne ~= nil then
	local placement = BGD_Placement({
		actif = function() return Civ6Proxy_ChoixEquipe ~= nil and Civ6Proxy_ChoixEquipe() == 1; end,
		concerne = BGD_Concerne,
		hoteCompatible = function()
			local version = BGD_AnnonceDe(Network.GetGameHostPlayerID());
			return version ~= nil and version == BGD.version and BGD_HoteNousVoit();
		end,
		jeton = BGD_JetonDeLHote,
		identite = BGD_Identite,
		prive = BGD_Prive,
		journal = function(texte) BGD_Journal("placement : " .. texte); end,
		txt = BGD_Txt,
	});
	BGD.placement = { tic = BGD_Protege(placement.tic) };
	Events.MultiplayerChat.Add(BGD_Protege(placement.chat));
	-- Comme les signaux d'équipe (salon.lua) : Network est en lecture seule, la globale est
	-- remplacée par une table qui renvoie tout à la précédente, sauf LaunchGame.
	if type(Network) == "table" and type(Network.LaunchGame) == "function" then
		local ok, err = pcall(function()
			local base = Network;
			local avant = BGD_Protege(placement.lancement);
			Network = setmetatable({
				BGD_Vrai = base.BGD_Vrai or base,
				LaunchGame = function(...)
					avant();
					return base.LaunchGame(...);
				end,
			}, { __index = base });
		end);
		if not ok then BGD_Journal("placement : Network.LaunchGame non enveloppé : " .. tostring(err)); end
	end
end
end)();
