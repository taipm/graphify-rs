import json
import subprocess
import threading
import time
import socket
import networkx as nx


def run():
    json.dumps({})
    subprocess.run(["true"])
    threading.Thread()
    time.sleep(0)
    socket.socket()
    nx.Graph()


def outer():
    def inner():
        return json.dumps({})
    return inner()


class Client:
    def connect(self):
        return socket.socket()
