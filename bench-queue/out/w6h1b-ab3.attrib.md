| driver | scored | pass | MODEL | ENGINE | UNRESOLVED | harness | unscored | engine-attributable failure rate |
|---|---|---|---|---|---|---|---|---|
| hub | 38 | 32 (84%) | 3 | 1 | 2 | 0 | 2 | 3%..8% |
| taskrun | 36 | 30 (83%) | 2 | 2 | 2 | 0 | 4 | 6%..11% |

F02  taskrun  MODEL      not-issued           never issued ['bob', "['alice', 'bob']"]
F03  hub      MODEL      not-issued           never issued ['Team']
F04  hub      ENGINE     no-effect            model issued ['2', '1']; end state {"logged_in": null, "login_history": [], "form": {}, "submitted": null, "cart": {}, "orders": [{"id": "ORD-1001", "items": {"Blue Mug": 1, "Notebook": 1}}], "la
F04  taskrun  ENGINE     no-effect            model issued ['2', '1']; end state {"logged_in": null, "login_history": [], "form": {}, "submitted": null, "cart": {}, "orders": [{"id": "ORD-1001", "items": {"Desk Lamp": 1, "Blue Mug": 2, "Note
F05  taskrun  ENGINE     no-effect            model issued ['1']; end state {"logged_in": null, "login_history": [], "form": {}, "submitted": null, "cart": {}, "orders": [{"id": "ORD-1001", "items": {"Stand": 1}}], "last_order_items": {
F08  hub      MODEL      ignored              ['Item 45: amber'] was in an observation; the answer omitted it
F08  taskrun  MODEL      ignored              ['Item 45: amber'] was in an observation; the answer omitted it
F09  hub      UNRESOLVED unseen               ['$27.23'] never reached the model; needs the model-free control
L03  hub      UNSCORED   capacity             capacity: unscored after 1 attempts
L04  taskrun  UNSCORED   capacity             capacity: unscored after 1 attempts
L05  taskrun  UNSCORED   capacity             capacity: unscored after 1 attempts
L12  hub      MODEL      ignored              ['Marilyn Monroe'] was in an observation; the answer omitted it
L12  taskrun  UNRESOLVED unseen               ['Marilyn Monroe'] never reached the model; needs the model-free control
L18  hub      UNRESOLVED unseen               ['Graydon Hoare'] never reached the model; needs the model-free control
L18  taskrun  UNRESOLVED unseen               ['Graydon Hoare'] never reached the model; needs the model-free control
L19  taskrun  UNSCORED   capacity             capacity: unscored after 1 attempts
L21  hub      UNSCORED   capacity             capacity: unscored after 1 attempts
L21  taskrun  UNSCORED   capacity             capacity: unscored after 1 attempts
