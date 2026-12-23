// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

using System;
using UnityEngine;

namespace Itsloopyo.Headshot
{
    /// <summary>The lock-on screen's words, for a game to put in its own voice. Each left empty is the package's own, in
    /// the player's language (<see cref="HeadshotTracker.lockOnLanguage"/>).</summary>
    [Serializable]
    public sealed class HeadshotLockOnText
    {
        [Tooltip("While no head is seen. Empty: \"Looking for your face\", in the player's language.")]
        public string looking = "";
        [Tooltip("Under looking. Empty: \"Make sure the camera can see you.\", in the player's language.")]
        public string lookingMore = "";
        [Tooltip("While a head is seen and the tracker waits for it to keep still. Empty: \"Hold still and look at the dot\", in the player's language.")]
        public string still = "";
        [Tooltip("Shown to a player who has not locked on after 6 seconds: the place to name the button that recenters (\"Or press R to lock on now.\"). Empty: nothing.")]
        public string hint = "";
        [Tooltip("Once locked on, for a moment. Empty: \"Tracking\", in the player's language.")]
        public string locked = "";
    }

    /// <summary>The lock-on screen's colours, for a game to put in its own look.</summary>
    [Serializable]
    public sealed class HeadshotLockOnColours
    {
        [Tooltip("The mark, and the brackets once locked on.")]
        public Color accent = new Color(0.94f, 0.65f, 0.23f);
        [Tooltip("The words and the brackets.")]
        public Color ink = new Color(0.95f, 0.94f, 0.92f);
        [Tooltip("What covers the game until it locks on; keep it translucent for the game to show through.")]
        public Color backdrop = new Color(0, 0, 0, 0.5f);
    }

    /// <summary>What a <see cref="HeadshotTracker"/> shows while it waits for its first centre: a mark to look at, and
    /// brackets that close in on it while the player keeps still. The tracker adds it and steps it. It is drawn with
    /// IMGUI, so it needs no canvas and works in every render pipeline, and it takes no input.</summary>
    [AddComponentMenu("")]
    internal sealed class HeadshotLockOnScreen : MonoBehaviour
    {
        // A lock waited for this long is shown. (A centre kept for the camera is taken up within it.)
        const float ShowAfter = 0.4f;
        // How long the locked words show.
        const float LockedFor = 0.7f;
        // A head seen this long with no lock is shown the hint.
        const float StuckAfter = 6f;
        // A head lost for less than this is not told of, so that a flicker does not change the words.
        const float LostAfter = 0.5f;

        internal bool Shown { get; private set; }
        internal bool Locked { get; private set; }
        internal float Near { get; private set; }
        internal string Title { get; private set; } = "";
        internal string More { get; private set; } = "";

        float waited, seen, lost = float.PositiveInfinity, lockedFor;
        HeadshotLockOnColours colours;
        GUIStyle style;

        void Awake() => useGUILayout = false;

        /// <summary>One frame: waiting for a lock or not, with lockOn from 0 to 1.</summary>
        internal void Step(float delta, bool waiting, float lockOn, bool tracking, HeadshotLockOnText text, HeadshotLockOnColours colours, string language)
        {
            this.colours = colours;
            var own = HeadshotLockOnWords.For(string.IsNullOrEmpty(language) ? HeadshotLockOnWords.SystemTag() : language);
            string Or(string given, int i) => string.IsNullOrEmpty(given) ? own[i] : given;
            if (waiting)
            {
                Locked = false;
                waited += delta;
                if (!Shown && waited < ShowAfter) return;
                Shown = enabled = true;
                Near = lockOn;
                lost = tracking ? 0 : lost + delta;
                if (tracking) seen += delta;
                bool looking = lost >= LostAfter;
                Title = looking ? Or(text.looking, 0) : Or(text.still, 2);
                More = looking ? Or(text.lookingMore, 1) : seen > StuckAfter ? text.hint : "";
            }
            else if (Shown && lockOn == 1f && lockedFor < LockedFor)
            {
                Locked = true;
                lockedFor += delta;
                Title = Or(text.locked, 3);
                More = "";
            }
            else Clear();
        }

        internal void Clear()
        {
            Shown = Locked = enabled = false;
            Near = waited = seen = lockedFor = 0;
            lost = float.PositiveInfinity;
        }

        void OnGUI()
        {
            if (!Shown || Event.current.type != EventType.Repaint) return;
            GUI.depth = -10000;
            float w = Screen.width, h = Screen.height;
            // (Laid out for a picture 720 high, and never too small to read.)
            float u = Mathf.Max(Mathf.Min(w, h) / 720f, 0.5f);
            var middle = new Vector2(w, h) / 2;
            if (!Locked) Fill(new Rect(0, 0, w, h), colours.backdrop);
            float reach = 66 * u * (Locked ? 0.5f : 1.4f - 0.8f * Near), thick = 5 * u;
            Brackets(middle, reach, thick, 1.5f * u, new Color(0, 0, 0, 0.6f));
            Brackets(middle, reach, thick, 0, Locked ? colours.accent : colours.ink);
            GUI.DrawTexture(new Rect(middle.x - 6 * u, middle.y - 6 * u, 12 * u, 12 * u), Texture2D.whiteTexture, ScaleMode.StretchToFill, true, 0, colours.accent, 0, 6 * u);
            if (style == null) style = new GUIStyle(GUI.skin.label) { alignment = TextAnchor.UpperCenter, wordWrap = true, padding = new RectOffset(), margin = new RectOffset() };
            float top = middle.y + 108 * u;
            top += Say(Title, top, 32 * u, FontStyle.Bold, u);
            Say(More, top + 4 * u, 19 * u, FontStyle.Normal, u);
        }

        static void Fill(Rect r, Color colour) => GUI.DrawTexture(r, Texture2D.whiteTexture, ScaleMode.StretchToFill, true, 0, colour, 0, 0);

        // Each corner is two bars, `edge` wider all round. (The one down the side starts past the one along the top.)
        static void Brackets(Vector2 middle, float reach, float thick, float edge, Color colour)
        {
            float arm = reach * 0.4f;
            for (int x = -1; x <= 1; x += 2)
                for (int y = -1; y <= 1; y += 2)
                {
                    Bar(middle + new Vector2(x * (reach - arm / 2), y * reach), arm + thick, thick, edge, colour);
                    Bar(middle + new Vector2(x * reach, y * (reach - arm / 2 - thick / 2)), thick, arm, edge, colour);
                }
        }

        static void Bar(Vector2 at, float width, float height, float edge, Color colour) =>
            Fill(new Rect(at.x - width / 2 - edge, at.y - height / 2 - edge, width + 2 * edge, height + 2 * edge), colour);

        float Say(string text, float top, float size, FontStyle weight, float u)
        {
            if (string.IsNullOrEmpty(text)) return 0;
            style.fontSize = Mathf.RoundToInt(size);
            style.fontStyle = weight;
            var content = new GUIContent(text);
            float margin = 16 * u, width = Screen.width - 2 * margin, height = style.CalcHeight(content, width);
            style.normal.textColor = new Color(0, 0, 0, 0.8f);
            style.Draw(new Rect(margin + 1.5f * u, top + 1.5f * u, width, height), content, false, false, false, false);
            style.normal.textColor = colours.ink;
            style.Draw(new Rect(margin, top, width, height), content, false, false, false, false);
            return height;
        }
    }
}
