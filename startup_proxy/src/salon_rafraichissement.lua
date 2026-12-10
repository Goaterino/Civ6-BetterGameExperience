-- Salon : deux coûts du salon de MPH (ou du jeu) évités, sans rien changer à ce qui est écrit ni envoyé.
(function()
	-- 1. Choix d'un dirigeant : le salon de MPH écrit la couleur alternative du joueur (remise à 0),
	-- puis le dirigeant. Chaque écriture relance un rafraîchissement complet de la partie et de tous
	-- les joueurs (GameSetup_ConfigurationChanged -> GameSetup_RefreshParameters, ~270 ms mesurées).
	-- L'écriture de la couleur reste faite et envoyée telle quelle (Network.BroadcastPlayerInfo, dans
	-- l'écriture) ; son rafraîchissement est mis en attente : celui de l'écriture suivante le couvre, et
	-- part de l'état final. Sans écriture suivante (sélecteur de couleur), il est fait à l'événement
	-- suivant (GameCoreEventPublishComplete, environ une image).
	if type(SetupParameters) == "table" and type(SetupParameters.SetParameterValue) == "function"
		and type(GameSetup_ConfigurationChanged) == "function" then
		local ecrire = SetupParameters.SetParameterValue;
		local changer = GameSetup_ConfigurationChanged;
		local retenir = false;
		local enAttente = false;

		GameSetup_ConfigurationChanged = function(...)
			if retenir then
				enAttente = true;
				return;
			end
			enAttente = false;
			return changer(...);
		end;

		SetupParameters.SetParameterValue = function(self, p, v)
			if retenir or self == nil or self.PlayerId == nil or p == nil or p.ParameterId ~= "PlayerColorAlternate" then
				return ecrire(self, p, v);
			end
			retenir = true;
			local ok, err = pcall(ecrire, self, p, v);
			retenir = false;
			if not ok then
				error(err, 0);
			end
		end;

		local function Rattraper()
			if enAttente and not retenir then
				enAttente = false;
				changer();
			end
		end
		if Events ~= nil and Events.GameCoreEventPublishComplete ~= nil then
			Events.GameCoreEventPublishComplete.Add(Rattraper);
		end
	end

	-- 3. Liste des dirigeants permis : pendant un rafraîchissement, chaque joueur dont un dirigeant
	-- devient permis ou interdit (pris par un autre, avec l'option « pas de doublons » de MPH) voit sa
	-- clé LEADER_VALUES réécrite (valeur annexe de PlayerLeader). Toute écriture pendant un
	-- rafraîchissement en demande un autre complet (g_NeedsAdditionalRefresh) : ~95 ms de plus par clic
	-- chez l'hôte, pour une passe qui ne change plus rien. Aucun paramètre du salon ne dépend de
	-- LEADER_VALUES (seul le jeu la lit, au lancement) : un lot d'écritures d'un joueur qui ne change
	-- que cette clé, sans changer son dirigeant, ne demande plus de rafraîchissement. L'écriture et
	-- l'envoi des infos du joueur restent faits. Tout autre lot, ou hors rafraîchissement : inchangé.
	if type(SetupParameters) == "table" and type(GameSetup_ConfigurationChanged) == "function"
		and type(SetupParameters.Config_BeginWrite) == "function" and type(SetupParameters.Config_EndWrite) == "function"
		and type(SetupParameters.Config_Write) == "function" and type(SetupParameters.Config_Read) == "function"
		and type(Player_WriteParameterValues) == "function" then
		(function()
			local lot = nil;           -- lot d'écritures d'un joueur en cours pendant un rafraîchissement
			local lotAnodin = false;   -- dernier lot fermé : seulement LEADER_VALUES changée
			local debut, fin = SetupParameters.Config_BeginWrite, SetupParameters.Config_EndWrite;
			local ecrireCle, effacer = SetupParameters.Config_Write, SetupParameters.Config_ClearParameterValues;
			local ecrireJoueur = Player_WriteParameterValues;
			local changer = GameSetup_ConfigurationChanged;

			SetupParameters.Config_BeginWrite = function(self, ...)
				lotAnodin = false;
				lot = (g_Refreshing == true and self ~= nil and self.PlayerId ~= nil) and { anodin = true } or nil;
				return debut(self, ...);
			end;

			-- Parameters_Config_EndWrite(o, change) appelle ceci, puis GameSetup_ConfigurationChanged
			-- seulement si change : sans lui, rien à éviter, et rien ne doit rester pour un appel suivant.
			SetupParameters.Config_EndWrite = function(self, change, ...)
				lotAnodin = lot ~= nil and lot.anodin and change and true or false;
				lot = nil;
				return fin(self, change, ...);
			end;

			SetupParameters.Config_Write = function(self, groupe, id, valeur, ...)
				local l = lot;
				if l ~= nil and l.anodin and id ~= "LEADER_VALUES" then
					local ok, avant = pcall(self.Config_Read or SetupParameters.Config_Read, self, groupe, id);
					-- Valeur identique : sans effet. Tables (listes) : comptées comme changées.
					if not ok or avant ~= valeur or type(valeur) == "table" then
						l.anodin = false;
					end
				end
				return ecrireCle(self, groupe, id, valeur, ...);
			end;

			if type(effacer) == "function" then
				SetupParameters.Config_ClearParameterValues = function(self, ...)
					if lot ~= nil then lot.anodin = false; end
					return effacer(self, ...);
				end;
			end

			-- Le dirigeant lui-même s'écrit par des appels natifs (SetLeaderTypeName), sans Config_Write.
			Player_WriteParameterValues = function(o, p, ...)
				local l = lot;
				if l == nil or not l.anodin then
					return ecrireJoueur(o, p, ...);
				end
				local pc = (PlayerConfigurations ~= nil and o ~= nil and o.PlayerId ~= nil) and PlayerConfigurations[o.PlayerId] or nil;
				local okAvant, avant = false, nil;
				if pc ~= nil then okAvant, avant = pcall(pc.GetLeaderTypeName, pc); end
				local r = ecrireJoueur(o, p, ...);
				local okApres, apres = false, nil;
				if pc ~= nil then okApres, apres = pcall(pc.GetLeaderTypeName, pc); end
				if not okAvant or not okApres or avant ~= apres then
					l.anodin = false;
				end
				return r;
			end;

			GameSetup_ConfigurationChanged = function(...)
				if lotAnodin and g_Refreshing == true then
					lotAnodin = false;
					return;
				end
				lotAnodin = false;
				return changer(...);
			end;
		end)();
	end

	-- 2. GetLocalModVersion (salon de MPH) parcourt tous les mods installés à chaque appel (~17 ms avec
	-- beaucoup de mods), deux fois par changement de joueur, chez tout le monde. Les versions locales
	-- sont gardées 5 s, et oubliées quand l'état des mods change.
	if type(GetLocalModVersion) == "function" and os ~= nil and type(os.clock) == "function" then
		local lire = GetLocalModVersion;
		local DUREE = 5;
		local versions = {};
		local depuis = nil;
		GetLocalModVersion = function(id)
			if id == nil then
				return lire(id);
			end
			local t = os.clock();
			if depuis == nil or t - depuis > DUREE or t < depuis then
				versions = {};
				depuis = t;
			end
			local v = versions[id];
			if v == nil then
				v = { lire(id) };
				versions[id] = v;
			end
			return v[1];
		end;
		if Events ~= nil and Events.ModStatusUpdated ~= nil then
			Events.ModStatusUpdated.Add(function() versions = {}; depuis = nil; end);
		end
	end
end)();
