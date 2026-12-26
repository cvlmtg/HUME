;;; core:help — lib/keys.scm: the keys the manual names, and the commands a key runs. See README.md's "Keys".

;;; Each modifier's name, then the prefixes that spell it, in the order a key is spelled.
(define help/modifiers
  '(("ctrl" "ctrl-" "c-") ("alt" "alt-" "a-") ("shift" "shift-" "s-")
    ("super" "super-") ("hyper" "hyper-") ("meta" "meta-")))

;;; Each named key's name, then its other spellings; the arrows are the manual's.
(define help/named-keys
  '(("space") ("tab") ("enter" "ret" "return" "cr") ("esc" "escape") ("<" "lt")
    ("backspace" "bs") ("delete" "del") ("insert" "ins") ("home") ("end") ("pageup") ("pagedown")
    ("up" "↑") ("down" "↓") ("left" "←") ("right" "→")
    ("keypadbegin") ("capslock") ("scrolllock") ("numlock") ("printscreen") ("pause") ("menu") ("null")
    ("mediaplay") ("mediapause") ("mediaplaypause") ("mediareverse") ("mediastop")
    ("mediafastforward") ("mediarewind") ("mediatracknext") ("mediatrackprevious") ("mediarecord")
    ("lowervolume") ("raisevolume") ("mutevolume")
    ("leftshift") ("leftcontrol") ("leftalt") ("leftsuper") ("lefthyper") ("leftmeta")
    ("rightshift") ("rightcontrol") ("rightalt") ("rightsuper") ("righthyper") ("rightmeta")
    ("isolevel3shift") ("isolevel5shift")))

;;; The number of the function key `name`, in lower case, spells, or `#f`.
(define (help/function-key name)
  (and (string-prefix? "f" name)
       (string-every (lambda (c) (char<=? #\0 c #\9)) name 1)
       (let ([number (string->number (substring name 1 (string-length name)))])
         (and number (<= number 255) number))))

;;; The name of the key `name` spells, a modifier's prefixes removed, or `#f`.
(define (help/key-name name)
  (let* ([lower (string-downcase name)]
         [named (find (lambda (key) (member lower key)) help/named-keys)]
         [number (help/function-key lower)])
    (cond [named (car named)]
          [number (string-append "f" (number->string number))]
          [(= (string-length name) 1) name]
          [else #f])))

;;; The key `name` with the modifiers `mods` held, spelled one way, or `#f`
;;; for shift alone on a character whose shifted one the keyboard layout decides.
(define (help/spell-key mods name)
  (let* ([shift? (member "shift" mods)]
         [char (and (= (string-length name) 1) (string-ref name 0))]
         [char (if (and char shift? (char<=? #\a char #\z)) (char-upcase char) char)]
         [upper? (and char (char-upper-case? char))])
    (and (not (and char shift? (not upper?) (every (lambda (mod) (equal? mod "shift")) mods)))
         (let ([mods (if upper? (delete "shift" mods) mods)])
           (string-append
             (string-concatenate
               (filter-map (lambda (modifier)
                             (and (member (car modifier) mods) (string-append (car modifier) "-")))
                           help/modifiers))
             (if char (string char) name))))))

;;; The key `token` names, as `bind-key!` reads one, spelled one way, or `#f`.
(define (help/parse-key token)
  (let loop ([rest token] [mods '()])
    (let* ([lower (string-downcase rest)]
           [prefix (find (lambda (prefix) (string-prefix? prefix lower)) (append-map cdr help/modifiers))])
      (if prefix
          (loop (substring rest (string-length prefix) (string-length rest))
                (cons (car (find (lambda (modifier) (member prefix (cdr modifier))) help/modifiers)) mods))
          (let ([name (help/key-name rest)])
            (and name (help/spell-key mods name)))))))

;;; The key sequence `text` names in `bind-key!`'s syntax, keys separated
;;; by whitespace, spelled one way, or `#f`.
(define (help/parse-keys text)
  (let* ([spaced (string-map (lambda (c) (if (char-whitespace? c) #\space c)) text)]
         [tokens (remove string-null? (string-split spaced " "))])
    (and (pair? tokens)
         (let ([keys (map help/parse-key tokens)])
           (and (every values keys) (string-join keys " "))))))

;;; The key sequence a query names: `bind-key!`'s syntax, else, for a text
;;; with no space, each character one key, so `gd` is `g d`.
(define (help/query-keys text)
  (or (help/parse-keys text)
      (and (not (string-index text char-whitespace?))
           (help/parse-keys (string-join (map string (string->list text)) " ")))))

;;; The keys the code spans of `text` name, a span naming none skipped.
(define (help/text-keys text)
  (filter-map help/parse-keys (help/code-spans text)))

;;; The `(keys block command)` key definitions of `lines`: a block's
;;; `Default key` names keys of its command, and the term of a block that
;;; names no command names keys of its own, `command` `#f`.
(define (help/key-definitions lines)
  (help/first-of-runs
    (append-map
      (lambda (block)
        (let ([definitions-of (lambda (text command)
                                (map (lambda (keys) (list keys block command)) (help/text-keys text)))]
              [default-key (help/block-label block "Default key")]
              [names (map help/name (help/code-spans (help/block-term block)))])
          (append
            (if (and default-key (pair? names)) (definitions-of default-key (car names)) '())
            (if (help/names-command? block) '() (definitions-of (help/block-term block) #f)))))
      (help/blocks lines))
    car cadr))

(define help/*key-index* (box #f))

;;; Every key the manual names, each with its `(command . place)` entries in
;;; page order.
(define (help/key-index)
  (or (unbox help/*key-index*)
      (let ([index (help/build-index
                     help/key-definitions car
                     (lambda (page title definition)
                       (cons (list-ref definition 2) (help/block-place page title (list-ref definition 1)))))])
        (set-box! help/*key-index* index)
        index)))

;;; The editor commands `keys` runs now in `pane`'s buffer.
(define (help/current-commands pane keys)
  (filter-map (lambda (command)
                (and (any (lambda (spelling) (equal? (help/parse-keys spelling) keys))
                          (hashmap-ref command 'keys))
                     (hashmap-ref command 'name)))
              (key-commands pane)))

;;; The `(label . place)` entries of the key sequence `keys`, and the
;;; commands it runs now that the manual has no entry for. When it runs a
;;; command now that the manual does not give it by default, its default
;;; commands and that one are labelled as such.
(define (help/key-entries pane keys)
  (let* ([defaults (hashmap-ref/default (help/key-index) keys '())]
         [default-commands (filter-map car defaults)]
         [current (help/current-commands pane keys)]
         [added (remove (lambda (command) (member command default-commands)) current)]
         [rebound? (and (pair? default-commands) (pair? added))]
         [label (lambda (command tag)
                  (string-append keys " → " command (if rebound? tag "")))])
    (values
      (append
        (map (lambda (entry)
               (cons (if (car entry) (label (car entry) " (default)") keys) (cdr entry)))
             defaults)
        (append-map (lambda (command)
                      (map (lambda (place) (cons (label command " (current)") place))
                           (help/places command)))
                    added))
      (remove (lambda (command) (pair? (help/places command))) added))))
