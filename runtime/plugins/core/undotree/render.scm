;;; core:undotree — render.scm. See README.md's "Graph".

;;; See README.md's "Age".
(define (undotree/age-unit secs)
  (cond
    [(< secs 60) (cons 1 "s")]
    [(< secs 3600) (cons 60 "m")]
    [(< secs 86400) (cons 3600 "h")]
    [else (cons 86400 "d")]))

(define (undotree/format-age secs)
  (let ([unit (undotree/age-unit secs)])
    (string-append (number->string (quotient secs (car unit))) (cdr unit))))

(define (undotree/secs-to-label-change secs)
  (let ([divisor (car (undotree/age-unit secs))])
    (- divisor (remainder secs divisor))))

;;; 1 is the least `secs-to-label-change` returns, so the walk stops at the first 1.
(define (undotree/next-change-secs newest-first)
  (let loop ([nodes (cdr newest-first)]
             [soonest (undotree/secs-to-label-change (hashmap-ref (car newest-first) 'age-secs))])
    (if (or (null? nodes) (= soonest 1))
        soonest
        (loop (cdr nodes)
              (min soonest (undotree/secs-to-label-change (hashmap-ref (car nodes) 'age-secs)))))))

;; ── Lanes ────────────────────────────────────────────────────────────────────

(define (undotree/lanes-waiting-for lanes id)
  (let loop ([lanes lanes] [i 0] [found '()])
    (cond
      [(null? lanes) (reverse found)]
      [(equal? (car lanes) id) (loop (cdr lanes) (+ i 1) (cons i found))]
      [else (loop (cdr lanes) (+ i 1) found)])))

(define (undotree/first-free-lane lanes)
  (or (list-index not lanes) (length lanes)))

(define (undotree/advance-lanes lanes column merging parent)
  (let loop ([lanes lanes] [i 0] [rev '()])
    (if (null? lanes)
        (reverse (drop-while not rev))
        (loop (cdr lanes) (+ i 1)
              (cons (cond
                      [(= i column) parent]
                      [(member i merging) #f]
                      [else (car lanes)])
                    rev)))))

;; ── Graph cells ──────────────────────────────────────────────────────────────

(define (undotree/graph-cell lane i column merging)
  (cond
    [(= i column) "o"]
    [(member i merging) "'"]
    [lane "|"]
    [else " "]))

(define (undotree/graph-row lanes column merging)
  (let ([bus-end (if (pair? merging) (apply max merging) column)])
    (let loop ([lanes lanes] [i 0] [rev '()])
      (if (null? lanes)
          (string-concatenate-reverse rev)
          (let ([cell (undotree/graph-cell (car lanes) i column merging)])
            (loop (cdr lanes) (+ i 1)
                  (cond
                    [(null? (cdr lanes)) (cons cell rev)]
                    [(and (<= column i) (< i bus-end)) (cons "-" (cons cell rev))]
                    [else (cons " " (cons cell rev))])))))))

;;; See README.md's "Graph".
(define (undotree/layout nodes lanes laid-out)
  (if (null? nodes)
      (reverse laid-out)
      (let* ([node (car nodes)]
             [waiting (undotree/lanes-waiting-for lanes (hashmap-ref node 'id))]
             [column (if (null? waiting) (undotree/first-free-lane lanes) (car waiting))]
             [merging (if (null? waiting) '() (cdr waiting))]
             [wide (if (= column (length lanes)) (append lanes (list #f)) lanes)])
        (undotree/layout
         (cdr nodes)
         (undotree/advance-lanes wide column merging (hashmap-ref node 'parent))
         (cons (undotree/graph-row wide column merging) laid-out)))))

;;; See README.md's "Graph".
(define undotree/*layout-memo* (box #f))

(define-record-type <undotree/graph-layout>
  (undotree/graph-layout graphs width position)
  undotree/graph-layout?
  (graphs undotree/graph-layout-graphs)
  (width undotree/graph-layout-width)
  (position undotree/graph-layout-position))

(define (undotree/shape-key node)
  (cons (hashmap-ref node 'id) (hashmap-ref node 'parent)))

;;; Whether `nodes` have the ids and parents of `key`'s pairs, in order.
(define (undotree/same-shape? nodes key)
  (let loop ([nodes nodes] [key key])
    (cond
      [(null? nodes) (null? key)]
      [(null? key) #f]
      [(and (eqv? (hashmap-ref (car nodes) 'id) (car (car key)))
            (eqv? (hashmap-ref (car nodes) 'parent) (cdr (car key))))
       (loop (cdr nodes) (cdr key))]
      [else #f])))

(define (undotree/positions oldest-first)
  (let loop ([nodes oldest-first] [i 0] [acc (hash)])
    (if (null? nodes)
        acc
        (loop (cdr nodes) (+ i 1) (hashmap-set acc (hashmap-ref (car nodes) 'id) i)))))

(define (undotree/graphs oldest-first newest-first)
  (let ([memo (unbox undotree/*layout-memo*)]
        [newest (car newest-first)])
    (cond
      [(and memo (undotree/same-shape? newest-first (car memo))) (cdr memo)]
      [(and memo
            (eqv? (hashmap-ref newest 'parent) (car (car (car memo))))
            (undotree/same-shape? (cdr newest-first) (car memo)))
       (let* ([previous (cdr memo)]
              [graphs (undotree/graph-layout-graphs previous)]
              [layout (undotree/graph-layout
                       (vector-append graphs (vector "o"))
                       (undotree/graph-layout-width previous)
                       (hashmap-set (undotree/graph-layout-position previous)
                                    (hashmap-ref newest 'id) (vector-length graphs)))])
         (set-box! undotree/*layout-memo*
                   (cons (cons (undotree/shape-key newest) (car memo)) layout))
         layout)]
      [else
       (let* ([graphs (undotree/layout newest-first '() '())]
              [layout (undotree/graph-layout (list->vector (reverse graphs))
                                             (apply max (map string-length graphs))
                                             (undotree/positions oldest-first))])
         (set-box! undotree/*layout-memo*
                   (cons (map undotree/shape-key newest-first) layout))
         layout)])))

;; ── Rows ─────────────────────────────────────────────────────────────────────

(define (undotree/span start end scope selected-scope)
  (hash 'start-char start 'end-char end 'scope scope 'selected-scope selected-scope))

(define undotree/current-scope "diagnostic.warning.message")
(define undotree/saved-scope "diagnostic.info.message")

(define (undotree/marker-span flag cell scope selected-scope)
  (if flag
      (list (undotree/span cell (+ cell 1) scope selected-scope))
      '()))

;;; See README.md's "Graph" for the scopes.
(define (undotree/format-row node graph age graph-width age-width)
  (let* ([current? (hashmap-ref node 'current?)]
         [saved? (hashmap-ref node 'saved?)]
         [marked-scope (cond [current? undotree/current-scope]
                             [saved? undotree/saved-scope]
                             [else #f])]
         [row (hash 'text (string-append
                           " "
                           (string-pad-right graph graph-width)
                           "  "
                           (if current? "@" " ")
                           (if saved? "S" " ")
                           " "
                           (string-pad age age-width))
                    'spans (append
                            (list (undotree/span 1 (+ 1 (string-length graph)) "markup.bold"
                                                 (or marked-scope "ui.menu.selected")))
                            (undotree/marker-span current? (+ graph-width 3)
                                                  "diagnostic.warning.message-text"
                                                  undotree/current-scope)
                            (undotree/marker-span saved? (+ graph-width 4)
                                                  "diagnostic.info.message-text"
                                                  undotree/saved-scope)))])
    (if marked-scope (hashmap-set row 'selected-scope marked-scope) row)))

(define-record-type <undotree/rendered>
  (undotree/rendered nodes render row-of current current-node next-change-secs)
  undotree/rendered?
  (nodes undotree/rendered-nodes)
  (render undotree/rendered-render)
  (row-of undotree/rendered-row-of)
  (current undotree/rendered-current)
  (current-node undotree/rendered-current-node)
  (next-change-secs undotree/rendered-next-change-secs))

;;; See README.md's "Graph" for the input and result shapes.
(define (undotree/render nodes)
  (let* ([newest-first (reverse nodes)]
         [layout (undotree/graphs nodes newest-first)]
         [graphs (undotree/graph-layout-graphs layout)]
         [position (undotree/graph-layout-position layout)]
         [graph-width (undotree/graph-layout-width layout)]
         [newest (- (vector-length graphs) 1)]
         [row-of (lambda (id)
                   (let ([i (hashmap-ref/default position id #f)])
                     (and i (- newest i))))]
         [age-width (max 3 (string-length
                            (undotree/format-age (hashmap-ref (car nodes) 'age-secs))))]
         [current-node (find (lambda (node) (hashmap-ref node 'current?)) newest-first)])
    (undotree/rendered
     newest-first
     (lambda (rows budget)
       (map (lambda (node)
              (undotree/format-row
               node (vector-ref graphs (hashmap-ref position (hashmap-ref node 'id)))
               (undotree/format-age (hashmap-ref node 'age-secs))
               graph-width age-width))
            rows))
     row-of
     (row-of (hashmap-ref current-node 'id))
     current-node
     (undotree/next-change-secs newest-first))))
