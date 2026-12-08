-- Filtre d'affichage des listes de dirigeants du salon et de la configuration solo.
(function()
	local groupes = {
		a = "àáâãäåāăąǎạảấầẩẫậắằẳẵặ",
		c = "çćĉċč", d = "ďđð", e = "èéêëēĕėęěẹẻẽếềểễệ",
		g = "ĝğġģ", h = "ĥħ", i = "ìíîïĩīĭįıǐịỉ", j = "ĵ",
		k = "ķ", l = "ĺļľł", n = "ñńņň",
		o = "òóôõöøōŏőǒọỏốồổỗộớờởỡợơ",
		r = "ŕŗř", s = "śŝşšș", t = "ţťț",
		u = "ùúûüũūŭůűųǔụủứừửữựư", w = "ŵ",
		y = "ýÿŷỳỵỷỹ", z = "źżž",
	};
	local lettres = { ["æ"] = "ae", ["œ"] = "oe", ["ß"] = "ss" };
	local caractere = "[%z\1-\127\194-\244][\128-\191]*";
	for lettre, variantes in pairs(groupes) do
		for variante in variantes:gmatch(caractere) do
			lettres[variante] = lettre;
		end
	end

	local function Normaliser(texte)
		-- Enlever aussi les accents saisis sous forme de caractères combinants (U+0300 à U+036F).
		local minuscule = Locale.ToLower(texte):gsub("\204[\128-\191]", ""):gsub("\205[\128-\175]", "");
		return minuscule:gsub(caractere, lettres);
	end

	local function Filtrer(valeurs, recherche)
		if recherche == "" then return valeurs; end
		local resultats = {};
		local civilisations = {};
		for _, valeur in ipairs(valeurs) do
			if valeur.Domain and not civilisations[valeur.Domain] then
				local noms = {};
				for _, joueur in ipairs(CachedQuery("SELECT LeaderType, CivilizationName FROM Players WHERE Domain = ?", valeur.Domain) or {}) do
					noms[joueur.LeaderType] = Normaliser(Locale.Lookup(joueur.CivilizationName));
				end
				civilisations[valeur.Domain] = noms;
			end
			local noms = civilisations[valeur.Domain];
			local civilisation = noms and noms[valeur.Value] or "";
			if Normaliser(valeur.Name or ""):find(recherche, 1, true) or civilisation:find(recherche, 1, true) then
				table.insert(resultats, valeur);
			end
		end
		return resultats;
	end

	-- Mêmes valeurs, aux yeux du pilote du jeu (ValuesMatch, PlayerSetupLogic.lua) et de l'affichage.
	local function MemesValeurs(a, b)
		if a == nil or b == nil or #a ~= #b then return false; end
		for i, v in ipairs(b) do
			local w = a[i];
			if w.QueryId ~= v.QueryId or w.QueryIndex ~= v.QueryIndex or w.Value ~= v.Value or w.Domain ~= v.Domain
				or w.Name ~= v.Name or w.Invalid ~= v.Invalid or w.InvalidReason ~= v.InvalidReason then
				return false;
			end
		end
		return true;
	end

	-- Marge entre la bordure dorée du cadre et son contenu, et place de la loupe dans le champ.
	local MARGE = 6;
	local LOUPE = 25;

	-- Le jeu donne au cadre la largeur des lignes et de la barre de défilement, sans marge : les
	-- lignes couvrent la bordure de gauche et la barre celle de droite. Élargir le cadre des deux
	-- marges et y placer les lignes, la barre et le champ.
	local function AjusterLargeur(liste, entete, grille, panneau)
		local okPile, pile = pcall(function() return liste:GetStack(); end);
		local barre = panneau:GetScrollBar();
		if not (okPile and pile and barre) then return; end
		-- Sans résultat, la pile n'a plus de largeur : garder celle de la liste complète.
		local lignes = math.max(pile:GetSizeX(), entete.LargeurLignes or 0);
		if lignes <= 0 then return; end
		entete.LargeurLignes = lignes;
		local largeurBarre = barre:GetSizeX();
		local largeur = lignes + largeurBarre + 2 * MARGE;
		grille:SetSizeX(largeur);
		panneau:SetSizeX(lignes);
		-- Place de la barre toujours réservée : les lignes ne bougent pas quand elle disparaît.
		local gauche = MARGE;
		local ancreX = panneau:GetAnchor():match("^([LCR])");
		if ancreX == "C" then
			panneau:SetOffsetX(gauche - math.floor((largeur - lignes) / 2));
		elseif ancreX == "R" then
			panneau:SetOffsetX(largeur - lignes - gauche);
		else
			panneau:SetOffsetX(gauche);
		end

		local largeurChamp = largeur - 2 * MARGE;
		entete.Conteneur:SetSizeX(largeur);
		entete.Fond:SetSizeX(largeurChamp);
		entete.Champ:SetSizeX(largeurChamp - LOUPE - MARGE);
		entete.Conteneur:ReprocessAnchoring();
	end

	local function AjouterRecherche(liste, pilote)
		local grille = liste:GetGrid();
		local panneau = liste:GetScrollPanel();
		local entete = liste.BGD_RechercheDirigeants;
		if not entete then
			-- L'entête est dans le cadre du menu, en dehors du panneau qui défile.
			entete = {};
			ContextPtr:BuildInstanceForControl("BGD_RechercheDirigeants", entete, grille);
			entete.Indication:SetText(BGD_Txt("LOC_BGD_RECHERCHE_DIRIGEANTS"));
			entete.DecalagePanneau = panneau:GetOffsetY();
			liste.BGD_RechercheDirigeants = entete;
		end

		local hauteurEntete = entete.Conteneur:GetSizeY();
		local ancreY = panneau:GetAnchor():match(",([TCB])$");
		local partAncree = ({ T = 0, C = 0.5, B = 1 })[ancreY] or 0;
		local afficher = pilote.UpdateValues;
		local saisie = "";
		local valeurs;
		local hauteurComplete;
		-- Dimensions du cadre posées ici en dernier : le pilote du jeu les remet aux siennes quand il
		-- reconstruit la liste.
		local largeurPosee, hauteurPosee;

		local function Actualiser()
			if not valeurs then return; end
			local recherche = Normaliser(saisie:match("^%s*(.-)%s*$"));
			local ancienneHauteur = grille:GetSizeY();
			local ancienDecalage = grille:GetOffsetY();

			-- Le jeu calcule les dimensions et la barre de défilement à partir de ses entrées.
			-- Repartir de son décalage vertical d'origine, puis ajouter les marges et l'entête.
			panneau:SetOffsetY(entete.DecalagePanneau);
			afficher(Filtrer(valeurs, recherche));
			liste:CalculateInternals(); -- Même si le pilote solo a réutilisé ses entrées.
			AjusterLargeur(liste, entete, grille, panneau);
			local hauteurNative = grille:GetSizeY();
			if recherche == "" then
				hauteurComplete = hauteurNative;
			end
			-- Garder le cadre à sa hauteur normale pendant la saisie : le champ reste en place
			-- et le jeu peut choisir le bon sens d'ouverture à la prochaine ouverture.
			local hauteur = math.max(hauteurNative, hauteurComplete or 0) + hauteurEntete;
			grille:SetSizeY(hauteur);
			panneau:SetOffsetY(entete.DecalagePanneau + hauteurEntete - (hauteur - hauteurNative) * partAncree);
			if liste:IsOpen() and liste:IsOffBottom() then
				grille:SetOffsetY(ancienDecalage + ancienneHauteur - hauteur);
			end
			grille:ReprocessAnchoring();
			largeurPosee, hauteurPosee = grille:GetSizeX(), grille:GetSizeY();
		end

		local function ModifierSaisie()
			local texte = entete.Champ:GetText() or "";
			if texte == saisie then return; end
			saisie = texte;
			entete.Indication:SetHide(saisie ~= "");
			Actualiser();
			panneau:SetScrollValue(0);
		end

		entete.Champ:RegisterStringChangedCallback(ModifierSaisie);
		entete.Champ:SetText("");
		entete.Indication:SetHide(false);
		liste:RegisterOpenToggleCallback(function(ouvert)
			if not ouvert then return; end
			-- SetText ne déclenche pas toujours le rappel de saisie : tout remettre à zéro ici.
			entete.Champ:SetText("");
			entete.Indication:SetHide(false);
			if saisie ~= "" then
				saisie = "";
				Actualiser();
			else
				AjusterLargeur(liste, entete, grille, panneau);
				grille:ReprocessAnchoring();
				largeurPosee = grille:GetSizeX();
			end
			panneau:SetScrollValue(0);
			entete.Champ:TakeFocus();
		end);
		-- UpdateValue et SetEnabled continuent à recevoir la sélection et les permissions
		-- du jeu. Seule la liste transmise au moteur d'affichage est filtrée.
		-- Le salon repasse sur la liste de chaque joueur à chaque changement de configuration, souvent
		-- plusieurs fois. Sans recherche en cours, des valeurs identiques à celles affichées et un cadre
		-- resté aux dimensions posées ici : rien à refaire. Le pilote du jeu s'arrête de même (son cache,
		-- PlayerSetupLogic.lua), celui de MPH reconstruirait toutes les lignes.
		pilote.UpdateValues = function(nouvellesValeurs)
			local inchange = saisie == "" and hauteurPosee ~= nil and MemesValeurs(valeurs, nouvellesValeurs)
				and grille:GetSizeX() == largeurPosee and grille:GetSizeY() == hauteurPosee;
			valeurs = nouvellesValeurs;
			if not inchange then
				Actualiser();
			end
		end;
	end

	local function Envelopper(base)
		if type(base) ~= "function" then return base; end
		return function(joueur, instance, nomListe, ...)
			base(joueur, instance, nomListe, ...);
			local parametres = GetPlayerParameters(joueur);
			local pilotes = parametres and parametres.Controls.PlayerLeader;
			local pilote = pilotes and pilotes[#pilotes];
			if pilote and pilote.UpdateValues then
				local ok, erreur = pcall(AjouterRecherche, instance[nomListe], pilote);
				if not ok then print("BGE : recherche de dirigeants : " .. tostring(erreur)); end
			end
		end;
	end

	SetupLeaderPulldown = Envelopper(SetupLeaderPulldown);
	SetupSplitLeaderPulldown = Envelopper(SetupSplitLeaderPulldown);
end)();
