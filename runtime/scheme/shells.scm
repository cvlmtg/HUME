;;; runtime/scheme/shells.scm — the declarations of the library (hume shells).
;;; The dialect contract and each dialect's rules: shells.md, this directory.

(import (scheme base) (scheme char) (scheme process-context)
        (srfi 1) (srfi 128) (srfi 146 hash) (srfi 152)
        (hume editor) (hume fs) (hume platform) (hume process) (hume text))
(export register-shell-dialect! shell-word shell-word? shell-word-start
        shell-word-end shell-word-command? shell-word-typed shell-word-dir
        shell-word-open shell-word-prefix shell/posix-parse shell/posix-write
        shell/fish-parse shell/fish-write shell/pwsh-parse shell/pwsh-write
        shell/cmd-parse shell/cmd-write)
(begin
  ;; ── The word record ─────────────────────────────────────────────────────────

  (define-record-type <shell-word>
    (shell-word start end command? typed dir open prefix)
    shell-word?
    (start shell-word-start)
    (end shell-word-end)
    (command? shell-word-command?)
    (typed shell-word-typed)
    (dir shell-word-dir)
    (open shell-word-open)
    (prefix shell-word-prefix))

  ;; ── Registry ────────────────────────────────────────────────────────────────

  (define *shell-dialects* '())

  (define (register-shell-dialect! name
                                   #:programs programs
                                   #:program-extensions [program-extensions '(".exe")]
                                   #:parse parse
                                   #:write write)
    (unless (and (string? name) (list? programs) (list? program-extensions)
                 (procedure? parse) (procedure? write))
      (error "register-shell-dialect!: expected a name, #:programs and #:program-extensions lists, and #:parse and #:write procedures"))
    (set! *shell-dialects*
          (cons (cons name (hash 'name name
                                 'programs (map string-downcase programs)
                                 'program-extensions program-extensions
                                 'parse parse
                                 'write write))
                (alist-delete name *shell-dialects*))))

  (define (%shell-replace-all text from to)
    (string-join (string-split text from) to))

  (define (%shell-dialect-for program)
    (let* ((slashed (string-map (lambda (c) (if (char=? c #\\) #\/ c)) program))
           (file (string-downcase (path-file-name slashed)))
           (name (if (string-suffix? ".exe" file)
                     (substring file 0 (- (string-length file) 4))
                     file))
           (entry (find (lambda (entry) (member name (hashmap-ref (cdr entry) 'programs)))
                         *shell-dialects*)))
      (and entry (cdr entry))))

  ;; ── Shared scanning ─────────────────────────────────────────────────────────

  (define-record-type <%shell-rules>
    (%shell-rules escape escape-in quotes operators starters keywords separators tilde? read)
    %shell-rules?
    (escape %shell-rules-escape)
    (escape-in %shell-rules-escape-in)
    (quotes %shell-rules-quotes)
    (operators %shell-rules-operators)
    (starters %shell-rules-starters)
    (keywords %shell-rules-keywords)
    (separators %shell-rules-separators)
    (tilde? %shell-rules-tilde?)
    (read %shell-rules-read))

  (define-record-type <%shell-unit>
    (%shell-unit value n extendable?)
    %shell-unit?
    (value %shell-unit-value)
    (n %shell-unit-n)
    (extendable? %shell-unit-extendable?))

  (define (%shell-blank? c) (memv c '(#\space #\tab #\newline)))

  (define (%shell-char-at input i)
    (and (< i (string-length input)) (string-ref input i)))

  (define (%shell-scan rules input cursor)
    (define escape (%shell-rules-escape rules))
    (define escape-in (%shell-rules-escape-in rules))
    (define quotes (%shell-rules-quotes rules))
    (define operators (%shell-rules-operators rules))
    (define starters (%shell-rules-starters rules))
    (define keywords (%shell-rules-keywords rules))
    (define separators (%shell-rules-separators rules))
    (define read (%shell-rules-read rules))
    (define start 0)
    (define open #f)
    (define last #f)
    (define before #f)
    (define typed-end 0)
    (define typed-open #f)
    (define typed-separator "")
    (define dir "")
    (define tail '())
    (define (starts-command?)
      (if (or (not before) (eq? before 'command) (memv before starters)) #t #f))
    (define (take! unit to)
      (when (<= to cursor)
        (let* ((value (%shell-unit-value unit))
               (n (string-length value)))
          (set! tail (cons value tail))
          (when (and (> n 0) (memv (string-ref value (- n 1)) separators))
            (set! dir (string-append dir (string-concatenate-reverse tail)))
            (set! tail '())
            (set! typed-end to)
            (set! typed-open open)
            (set! typed-separator
                  (if (%shell-unit-extendable? unit) (substring value (- n 1) n) ""))))))
    (define (unit! unit i)
      (let ((to (+ i 1 (%shell-unit-n unit))))
        (take! unit to)
        to))
    (define (finish end)
      (shell-word start end (starts-command?)
                  (string-append (substring input start typed-end) typed-separator) dir typed-open
                  (string-concatenate-reverse tail)))
    (define nothing (%shell-unit "" 0 #f))
    (define end (string-length input))
    (let loop ((i 0))
      (if (= i end)
          (finish i)
          (let ((c (string-ref input i)) (next (+ i 1)))
            (cond
              ((and escape (char=? c escape) (or (not open) (memv open escape-in)))
               (set! last c)
               (if (= next end)
                   (loop (unit! nothing i))
                   (loop (unit! (or (read open c input next)
                                    (%shell-unit (string (string-ref input next)) 1 #f))
                                i))))
              ((and open (char=? c open))
               (set! last c)
               (let ((r (read open c input next)))
                 (if r
                     (loop (unit! r i))
                     (begin (set! open #f)
                            (loop (unit! nothing i))))))
              ((and (not open) (memv c quotes))
               (set! last c)
               (set! open c)
               (when (and (= i typed-end) (<= next cursor))
                 (set! typed-end next)
                 (set! typed-open c)
                 (set! typed-separator ""))
               (loop (unit! nothing i)))
              ((and (not open) (or (%shell-blank? c) (memv c operators)))
               (if (>= i cursor)
                   (finish i)
                   (begin
                     (set! last (cond ((memv c operators) c)
                                      ((and (member (substring input start i) keywords)
                                            (starts-command?))
                                       'command)
                                      (else last)))
                     (set! before last)
                     (set! start next)
                     (set! typed-end next)
                     (set! typed-open #f)
                     (set! typed-separator "")
                     (set! dir "")
                     (set! tail '())
                     (loop next))))
              ((and (not open) (%shell-rules-tilde? rules) (= i start) (char=? c #\~)
                    (memv (%shell-char-at input next) separators) (home-dir))
               => (lambda (home)
                    (set! last c)
                    (loop (unit! (%shell-unit home 0 #f) i))))
              (else
               (set! last c)
               (loop (unit! (or (read open c input next) (%shell-unit (string c) 0 #f)) i))))))))

  (define (%shell-map-chars name escape-char)
    (if (not (string-any escape-char name))
        name
        (apply string-append (map (lambda (c) (or (escape-char c) (string c))) (string->list name)))))

  (define (%shell-var-char? c first?)
    (let ((n (char->integer c)))
      (or (and (>= n 65) (<= n 90)) (and (>= n 97) (<= n 122)) (= n 95)
          (and (not first?) (>= n 48) (<= n 57)))))

  (define (%shell-var-end input i)
    (let loop ((j i))
      (let ((c (%shell-char-at input j)))
        (if (and c (%shell-var-char? c (= j i)))
            (loop (+ j 1))
            j))))

  (define (%shell-env name literal n extendable?)
    (let ((value (get-environment-variable name)))
      (%shell-unit (or value literal) n extendable?)))

  (define (%shell-dollar input i braces?)
    (if (and braces? (eqv? (%shell-char-at input i) #\{))
        (let ((name-end (%shell-var-end input (+ i 1))))
          (if (and (> name-end (+ i 1)) (eqv? (%shell-char-at input name-end) #\}))
              (let ((name (substring input (+ i 1) name-end)))
                (%shell-env name (string-append "${" name "}") (+ (string-length name) 2) #f))
              (%shell-unit "${" 1 #f)))
        (let ((name-end (%shell-var-end input i)))
          (and (> name-end i)
               (let ((name (substring input i name-end)))
                 (%shell-env name (string-append "$" name) (string-length name) #t))))))

  (define (%shell-control-unit c)
    (case c [(#\n) (%shell-unit "\n" 1 #f)] [(#\t) (%shell-unit "\t" 1 #f)] [(#\r) (%shell-unit "\r" 1 #f)] [else #f]))

  (define (%shell-close open close?)
    (if (and open close?) (string open) ""))

  ;; ── POSIX sh ────────────────────────────────────────────────────────────────

  (define (%posix-read open c input i)
    (cond
      ((char=? c #\\)
       (and (eqv? open #\") (not (memv (string-ref input i) '(#\$ #\` #\" #\\ #\newline)))
            (%shell-unit "\\" 0 #f)))
      ((and (char=? c #\$) (not (eqv? open #\'))) (%shell-dollar input i #t))
      (else #f)))

  (define %posix-rules
    (%shell-rules #\\ '(#\") '(#\' #\") '(#\| #\; #\& #\( #\) #\< #\>) '(#\| #\; #\& #\() '()
                 '(#\/) #t %posix-read))

  (define (shell/posix-parse input cursor)
    (%shell-scan %posix-rules input cursor))

  (define %posix-special
    (string->list " \t\\'\"`$&;|()<>*?[]{}!#~"))

  (define (shell/posix-write word name close?)
    (let ((open (shell-word-open word)))
      (string-append
       (shell-word-typed word)
       (%shell-map-chars name
         (cond
           ((eqv? open #\') (lambda (c) (and (char=? c #\') "'\\''")))
           ((eqv? open #\") (lambda (c) (and (memv c '(#\$ #\` #\" #\\)) (string #\\ c))))
           (else (lambda (c) (cond ((char=? c #\newline) "'\n'")
                                   ((memv c %posix-special) (string #\\ c))
                                   (else #f))))))
       (%shell-close open close?))))

  (register-shell-dialect! "posix"
    #:programs '("sh" "bash" "zsh" "dash" "ksh" "ash" "mksh" "yash" "posh" "busybox")
    #:parse shell/posix-parse
    #:write shell/posix-write)

  ;; ── fish ────────────────────────────────────────────────────────────────────

  (define (%fish-read open c input i)
    (cond
      ((char=? c #\\)
       (cond
         ((not open)
          (%shell-control-unit (string-ref input i)))
         ((memv (string-ref input i) (if (eqv? open #\') '(#\' #\\) '(#\" #\$ #\\))) #f)
         (else (%shell-unit "\\" 0 #f))))
      ((and (char=? c #\$) (not (eqv? open #\'))) (%shell-dollar input i #f))
      (else #f)))

  (define %fish-rules
    (%shell-rules #\\ '(#\' #\") '(#\' #\") '(#\| #\; #\& #\( #\) #\< #\>) '(#\| #\; #\& #\()
                 '("and" "or" "not") '(#\/) #t %fish-read))

  (define (shell/fish-parse input cursor)
    (%shell-scan %fish-rules input cursor))

  (define %fish-special
    (string->list "\\'\"$&;|()<>*?~#{}[] "))

  (define (shell/fish-write word name close?)
    (let ((open (shell-word-open word)))
      (string-append
       (shell-word-typed word)
       (%shell-map-chars name
         (cond
           ((eqv? open #\') (lambda (c) (and (memv c '(#\' #\\)) (string #\\ c))))
           ((eqv? open #\") (lambda (c) (and (memv c '(#\" #\$ #\\)) (string #\\ c))))
           (else (lambda (c) (cond ((char=? c #\newline) "\\n")
                                   ((char=? c #\tab) "\\t")
                                   ((memv c %fish-special) (string #\\ c))
                                   (else #f))))))
       (%shell-close open close?))))

  (register-shell-dialect! "fish"
    #:programs '("fish")
    #:parse shell/fish-parse
    #:write shell/fish-write)

  ;; ── Windows shells ──────────────────────────────────────────────────────────

  (define %shell-pathext
    (remove string-null?
            (string-split (or (get-environment-variable "PATHEXT") ".COM;.EXE;.BAT;.CMD") ";")))

  (define (%shell-dir-separator name separator)
    (if (string-suffix? "/" name)
        (string-append (substring name 0 (- (string-length name) 1)) separator)
        name))

  ;; ── PowerShell ──────────────────────────────────────────────────────────────

  (define (%pwsh-dollar input i)
    (define (after-prefix prefix)
      (let loop ((j i) (k 0))
        (cond ((= k (string-length prefix)) j)
              ((let ((c (%shell-char-at input j)))
                 (and c (char=? (char-downcase c) (string-ref prefix k))))
               (loop (+ j 1) (+ k 1)))
              (else #f))))
    (cond
      ((after-prefix "{env:")
       => (lambda (after)
            (let ((name-end (%shell-var-end input after)))
              (and (> name-end after) (eqv? (%shell-char-at input name-end) #\})
                   (let ((name (substring input after name-end)))
                     (%shell-env name (string-append "${env:" name "}")
                                 (+ 6 (string-length name)) #f))))))
      ((after-prefix "env:")
       => (lambda (after)
            (let ((name-end (%shell-var-end input after)))
              (and (> name-end after)
                   (let ((name (substring input after name-end)))
                     (%shell-env name (string-append "$env:" name) (+ 4 (string-length name))
                                 #t))))))
      ((after-prefix "home")
       => (lambda (after)
            (and (not (let ((c (%shell-char-at input after))) (and c (%shell-var-char? c #f))))
                 (let ((home (home-dir)))
                   (and home (%shell-unit home 4 #t))))))
      (else #f)))

  (define (%pwsh-read open c input i)
    (cond
      ((char=? c #\`)
       (and (eqv? open #\") (%shell-control-unit (string-ref input i))))
      ((and open (char=? c open) (eqv? (%shell-char-at input i) open)) (%shell-unit (string open) 1 #f))
      ((and (char=? c #\$) (not (eqv? open #\'))) (%pwsh-dollar input i))
      (else #f)))

  (define %pwsh-rules
    (%shell-rules #\` '(#\") '(#\' #\") '(#\| #\; #\& #\( #\) #\{ #\} #\< #\> #\,)
                 '(#\| #\; #\& #\( #\{) '() '(#\\ #\/) #t %pwsh-read))

  (define (shell/pwsh-parse input cursor)
    (%shell-scan %pwsh-rules input cursor))

  (define %pwsh-special
    (string->list " \t'\"`$&;|(){}<>,@#"))

  (define %pwsh-separator (if (eq? (platform-os) 'windows) "\\" "/"))

  (define (shell/pwsh-write word name close?)
    (let ((open (shell-word-open word))
          (typed (shell-word-typed word))
          (name (%shell-dir-separator name %pwsh-separator)))
      (cond
        ((eqv? open #\')
         (string-append typed (%shell-replace-all name "'" "''") (%shell-close open close?)))
        ((eqv? open #\")
         (string-append typed
                        (%shell-map-chars name (lambda (c) (and (memv c '(#\` #\" #\$)) (string #\` c))))
                        (%shell-close open close?)))
        (else
         (let ((path (string-append (shell-word-dir word) name)))
           (if (string-any (lambda (c) (memv c %pwsh-special)) path)
               (string-append "'" (%shell-replace-all path "'" "''") (%shell-close #\' close?))
               (string-append typed name)))))))

  (register-shell-dialect! "pwsh"
    #:programs '("pwsh" "powershell")
    #:program-extensions (append %shell-pathext '(".ps1"))
    #:parse shell/pwsh-parse
    #:write shell/pwsh-write)

  ;; ── cmd ─────────────────────────────────────────────────────────────────────

  (define (%cmd-read open c input i)
    (and (char=? c #\%)
         (let* ((name-end (%shell-var-end input i))
                (value (and (> name-end i) (eqv? (%shell-char-at input name-end) #\%)
                            (get-environment-variable (substring input i name-end)))))
           (and value (%shell-unit value (+ (- name-end i) 1) #f)))))

  (define %cmd-rules
    (%shell-rules #\^ '() '(#\") '(#\& #\| #\< #\> #\( #\)) '(#\& #\| #\() '() '(#\\ #\/) #f %cmd-read))

  (define (shell/cmd-parse input cursor)
    (%shell-scan %cmd-rules input cursor))

  (define %cmd-special
    (string->list " \t&|<>^(),;="))

  (define (shell/cmd-write word name close?)
    (let ((open (shell-word-open word))
          (name (%shell-dir-separator name "\\")))
      (if open
          (string-append (shell-word-typed word) name (%shell-close open close?))
          (let ((path (string-append (shell-word-dir word) name)))
            (if (string-any (lambda (c) (memv c %cmd-special)) path)
                (string-append "\"" path (%shell-close #\" close?))
                (string-append (shell-word-typed word) name))))))

  (register-shell-dialect! "cmd"
    #:programs '("cmd")
    #:program-extensions %shell-pathext
    #:parse shell/cmd-parse
    #:write shell/cmd-write)

  ;; ── The `|` completion source ───────────────────────────────────────────────

  (define (%shell-parse dialect input cursor)
    (let ((word ((hashmap-ref dialect 'parse) input cursor)))
      (unless (and (shell-word? word)
                   (integer? (shell-word-start word)) (integer? (shell-word-end word))
                   (<= 0 (shell-word-start word) cursor (shell-word-end word) (string-length input))
                   (string? (shell-word-typed word)) (string? (shell-word-dir word))
                   (string? (shell-word-prefix word)))
        (error (string-append "shell dialect " (hashmap-ref dialect 'name)
                              ": #:parse must return a shell-word whose span holds the cursor, with string typed, dir and prefix")))
      word))

  (define (%shell-write dialect word name close?)
    (let ((text ((hashmap-ref dialect 'write) word name close?)))
      (unless (string? text)
        (error (string-append "shell dialect " (hashmap-ref dialect 'name)
                              ": #:write must return a string")))
      text))

  (define %completion-kind-folder 19)

  (define *shell-programs-warned* '())

  (define (%shell-complete id input cursor)
    (let* ((program (car (get-option "shell")))
           (dialect (%shell-dialect-for program)))
      (if (not dialect)
          (begin
            (unless (member program *shell-programs-warned*)
              (set! *shell-programs-warned* (cons program *shell-programs-warned*))
              (log! 'warning (string-append "| completion: no shell dialect for " program
                                         "; register one with register-shell-dialect!")))
            (completion-emit! id '()))
          (let* ((word (%shell-parse dialect input cursor))
                 (write-word (lambda (name close?) (%shell-write dialect word name close?)))
                 (prefix (shell-word-prefix word))
                 (item (lambda (name)
                         (let ((item (hash "label" name "insertText" (write-word name #t))))
                           (if (string-suffix? "/" name)
                               (hashmap-set item "kind" %completion-kind-folder)
                               item))))
                 (emit (lambda (names more?)
                         (completion-emit! id (map item names)
                                           #:more more?
                                           #:span (hash 'start-char (shell-word-start word)
                                                        'end-char (shell-word-end word))
                                           #:prefix (and (not more?) (> (length names) 1)
                                                         (let ((common (string-common-prefix names)))
                                                           (and (> (string-length common)
                                                                   (string-length prefix))
                                                                (write-word common #f))))))))
            (if (and (shell-word-command? word) (equal? (shell-word-dir word) ""))
                (%shell-stream-programs id prefix (hashmap-ref dialect 'program-extensions) emit)
                (emit (path-entries (shell-word-dir word) prefix) #f))))))

  (define *shell-scans* (hash))

  (define (%shell-stream-programs id prefix extensions emit)
    (set! *shell-scans*
          (hashmap-set *shell-scans* id
                       (path-programs prefix extensions
                                      (lambda (names done?)
                                        (when done?
                                          (set! *shell-scans* (hashmap-delete *shell-scans* id)))
                                        (emit names (not done?)))))))

  (define (%shell-cancel id)
    (let ((scan (hashmap-ref/default *shell-scans* id #f)))
      (when scan
        (set! *shell-scans* (hashmap-delete *shell-scans* id))
        (cancel-async! scan))))

  (register-completion-source! "shell" %shell-complete #:target 'minibuf #:match 'delegated
                               #:cancel %shell-cancel))
